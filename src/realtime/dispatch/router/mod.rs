//! Message router: a table from message type to handler (`PLAN.md` §2.3, T09).
//!
//! `room:join` and the six playback commands (T11) are registered here;
//! playlist handlers land in T12 via [`Router::register`]. Anything without
//! a handler gets a `room:error` nack with code `invalid_payload`. Every
//! mutating §2.3 type is role-gated here first (T10,
//! [`crate::realtime::gate`]): unauthorized senders get `room:error` /
//! `unauthorized` before the handler table is consulted.
//!
//! Rate limits: the WS buckets from [`crate::ratelimit::ws`] (§2.7) are
//! checked in [`Router::route`] for the hot types below. A hot message that
//! passes its bucket routes to its handler; one that exhausts its bucket
//! ends in `rate_limited` — the mechanism runs before the handlers do.
//! [`HandlerId`] and [`RouteOutcome`] are the handler table every transport
//! dispatches on; [`Router`] owns the table plus the WS buckets. Rate and
//! gate checks live in [`checks`]; unit tests live in `tests`.

mod checks;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use serde_json::Value;

use crate::ratelimit::keys::RoomUser;
use crate::ratelimit::ws::WsRateLimits;
use crate::realtime::gate::{self, UNAUTHORIZED_CODE};
use crate::realtime::playback::PlaybackOp;
use crate::realtime::playlist_cmd::PLAYLIST_MESSAGE_TYPES;
use crate::realtime::state::Role;
pub use checks::{
    INVALID_PAYLOAD_CODE, RATE_LIMITED_CODE, error_event, error_event_with_reason,
    rate_limit_kind_for,
};

use super::join::SessionKind;

/// Which dispatch handler owns a message type. `Join` is `room:join`;
/// `Playback` carries the playback command (T11). Playlist variants land in
/// T12 and register through [`Router::register`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HandlerId {
    /// `room:join` (see [`super::join`]).
    Join,
    /// A playback command (see [`crate::realtime::playback`]).
    Playback(PlaybackOp),
    /// A T12 playlist command (see [`crate::realtime::playlist_cmd`]).
    Playlist,
    /// A room slug upgrade: `room:slug:set` (see [`crate::ws::slug_rename`]).
    /// Owner-only like the security ops, but handled separately: the move
    /// touches the registry and the socket membership, not just the state.
    RoomSlugSet,
    /// A T24 playlist import (see [`crate::realtime::playlist_import`]).
    PlaylistImport,
    /// A room-security op: `room:password:set`, `room:password:clear`,
    /// `room:default-role:set`, `room:youtube-iframe:set`,
    /// `room:display-name:set`, `participant:role:update` (see
    /// [`crate::realtime::room_security`]). Passwords, the default role,
    /// and participant roles stay owner-only (see
    /// [`crate::realtime::gate`]); the display name admits moderators too
    /// (SYNC-150). The transport applies the mutation,
    /// persists, and fans out `room:snapshot` plus
    /// `room:admission:changed`.
    RoomSecurity,
    /// `participant:update` presence heartbeat (see
    /// [`crate::realtime::presence`]): the sender's entry absorbs the
    /// heartbeat and the room gets `presence:batch`.
    ParticipantUpdate,
    /// `seek:preview` live seek indicator (see
    /// [`crate::realtime::presence`]): sets/clears
    /// `playback.seekPreview` and fans out `room:control`.
    SeekPreview,
    /// `viewer:media:preferences` per-viewer per-item choice (see
    /// [`crate::realtime::presence`]): stored on the sender's entry, no
    /// fan-out; success answers nothing directly.
    ViewerPreferences,
    /// A T23 playlist preview (see [`crate::realtime::playlist_preview`]).
    PlaylistPreview,
    /// An L02 P2P signal (see [`crate::ws::signal`]).
    Signal,
}

/// What [`Router::route`] decided for one inbound message.
#[derive(Clone, Debug, PartialEq)]
pub enum RouteOutcome {
    /// Run the `room:join` flow (needs the store + config; see
    /// [`super::join::handle_join_fake`] for the tested flow).
    Join,
    /// Run a playback command against the room state (T11): the transport
    /// loads, applies, persists, and fans out `room:control`.
    Playback(PlaybackOp),
    /// Run a T12 playlist command: the transport loads the room, applies the
    /// op (resolving via T19 for add/retry), persists, and fans out
    /// `room:snapshot`. The payload is re-read from the inbound envelope.
    Playlist,
    /// Run a T24 playlist import: load the preview, add or report each
    /// entry, reply `playlist:import:result` on the sender's socket, and fan
    /// out `room:snapshot`. The payload is re-read from the inbound envelope.
    PlaylistImport,
    /// Run a T23 playlist preview: validate, enumerate flat, store, and
    /// reply `playlist:preview:result` on the sender's socket.
    PlaylistPreview,
    /// Run an L02 P2P signal: validate and forward to the target user's
    /// socket only. Signaling is never gated (see [`crate::realtime::gate`]);
    /// the WS bucket above still applies.
    Signal,
    /// Run a room-security op (`room:password:set`, `room:password:clear`,
    /// `room:default-role:set`, `room:youtube-iframe:set`,
    /// `room:display-name:set`, `participant:role:update`): the transport
    /// loads the room, applies the mutation (nacking `invalid_payload` on bad
    /// input, `target_not_in_room` for a non-participant role target, and
    /// `cannot_change_owner` for the owner's own entry), persists, and fans
    /// out `room:snapshot` plus `room:admission:changed`. The payload is
    /// re-read from the inbound envelope.
    RoomSecurity,
    /// Run a room slug upgrade (`room:slug:set`, SYNC-161): the transport
    /// checks the signed-in owner, moves the room to the new slug, marks it
    /// permanent, and fans out `room:snapshot` (with the new `roomId`) plus
    /// `room:admission:changed`. Refusals nack `unauthorized`,
    /// `slug_invalid`, `slug_taken`, or `room_not_found`.
    RoomSlugSet,
    /// Run `participant:update`: patch the sender's presence fields,
    /// persist, and fan out `presence:batch` to the room.
    ParticipantUpdate,
    /// Run `seek:preview`: set/clear `playback.seekPreview`, persist, and
    /// fan out `room:control`. The playback anchor never moves.
    SeekPreview,
    /// Run `viewer:media:preferences`: store the sender's per-item choice
    /// (validated against the playlist, bounded), persist, answer nothing.
    ViewerPreferences,
    /// Reply immediately with these S2C events (fan them out as-is).
    Reply(Vec<Value>),
}

/// Generic type-string → handler table plus the WS bucket check.
#[derive(Debug)]
pub struct Router {
    handlers: HashMap<String, HandlerId>,
    limits: WsRateLimits,
}

impl Router {
    /// Router with the `room:join` path and the six playback commands (T11)
    /// registered. Playlist commands (T12) use [`Router::register`].
    #[must_use]
    pub fn new() -> Self {
        let mut handlers = HashMap::new();
        handlers.insert("room:join".to_owned(), HandlerId::Join);
        for op in PlaybackOp::ALL {
            handlers.insert(op.message_type().to_owned(), HandlerId::Playback(op));
        }
        for msg_type in PLAYLIST_MESSAGE_TYPES {
            handlers.insert(msg_type.to_owned(), HandlerId::Playlist);
        }
        handlers.insert(
            crate::realtime::playlist_import::IMPORT_MESSAGE_TYPE.to_owned(),
            HandlerId::PlaylistImport,
        );
        handlers.insert(
            crate::realtime::playlist_preview::PREVIEW_MESSAGE_TYPE.to_owned(),
            HandlerId::PlaylistPreview,
        );
        handlers.insert(
            crate::ws::signal::SIGNAL_MESSAGE_TYPE.to_owned(),
            HandlerId::Signal,
        );
        handlers.insert(
            crate::ws::signal::SIGNAL_MESSAGE_TYPE_LEGACY.to_owned(),
            HandlerId::Signal,
        );
        for msg_type in [
            "room:password:set",
            "room:password:clear",
            "room:default-role:set",
            "room:youtube-iframe:set",
            "room:display-name:set",
            "participant:role:update",
        ] {
            handlers.insert(msg_type.to_owned(), HandlerId::RoomSecurity);
        }
        handlers.insert("room:slug:set".to_owned(), HandlerId::RoomSlugSet);
        handlers.insert(
            "participant:update".to_owned(),
            HandlerId::ParticipantUpdate,
        );
        handlers.insert("seek:preview".to_owned(), HandlerId::SeekPreview);
        handlers.insert(
            "viewer:media:preferences".to_owned(),
            HandlerId::ViewerPreferences,
        );
        Self {
            handlers,
            limits: WsRateLimits::new(),
        }
    }

    /// Register a handler for a message type (T10–T12 use this for
    /// playback/playlist commands).
    pub fn register(&mut self, msg_type: &str, handler: HandlerId) {
        self.handlers.insert(msg_type.to_owned(), handler);
    }

    /// Look up the handler for a message type, if any.
    #[must_use]
    pub fn handler_for(&self, msg_type: &str) -> Option<HandlerId> {
        self.handlers.get(msg_type).copied()
    }

    /// Route one inbound message. Hot types are bucket-checked first (needs
    /// the sender's `(room, user)` key; without a key no check is possible
    /// and the message flows on). Every mutating type in the §2.3 table is
    /// then role-gated in this one place (T10; playlist handlers land in
    /// T12): unauthorized senders get `room:error` / `unauthorized`,
    /// authorized ones fall through to the handler table — which still nacks
    /// `invalid_payload` until the handlers exist. Unknown types get
    /// `room:error` / `invalid_payload`. `room:join` is never gated.
    pub fn route(
        &self,
        msg_type: &str,
        key: Option<&RoomUser>,
        session_kind: SessionKind,
        role: Role,
    ) -> RouteOutcome {
        self.route_as(msg_type, key, session_kind, role, false)
    }

    /// [`Router::route`] with the account's site-admin status. A site admin
    /// may send `room:youtube-iframe:set` in any room (room settings, not
    /// membership rights); every other type still follows the room role.
    pub fn route_as(
        &self,
        msg_type: &str,
        key: Option<&RoomUser>,
        session_kind: SessionKind,
        role: Role,
        site_admin: bool,
    ) -> RouteOutcome {
        if let (Some(kind), Some(key)) = (rate_limit_kind_for(msg_type), key) {
            let check = self.limits.check(kind, key);
            if !check.allowed {
                let retry_ms = check.retry_after.as_millis().min(u128::from(u64::MAX)) as u64;
                // Bucket name + backoff only: the key holds room/user ids.
                tracing::debug!(bucket = ?kind, retry_after_ms = retry_ms, "ws rate limited");
                return RouteOutcome::Reply(vec![error_event(RATE_LIMITED_CODE, Some(retry_ms))]);
            }
        }
        let admin_setting = site_admin && msg_type == "room:youtube-iframe:set";
        if !admin_setting && !gate::authorize(session_kind, role, msg_type) {
            return RouteOutcome::Reply(vec![error_event(UNAUTHORIZED_CODE, None)]);
        }
        match self.handler_for(msg_type) {
            Some(HandlerId::Join) => RouteOutcome::Join,
            Some(HandlerId::RoomSlugSet) => RouteOutcome::RoomSlugSet,
            Some(HandlerId::Playback(op)) => RouteOutcome::Playback(op),
            Some(HandlerId::Playlist) => RouteOutcome::Playlist,
            Some(HandlerId::PlaylistImport) => RouteOutcome::PlaylistImport,
            Some(HandlerId::PlaylistPreview) => RouteOutcome::PlaylistPreview,
            Some(HandlerId::Signal) => RouteOutcome::Signal,
            Some(HandlerId::RoomSecurity) => RouteOutcome::RoomSecurity,
            Some(HandlerId::ParticipantUpdate) => RouteOutcome::ParticipantUpdate,
            Some(HandlerId::SeekPreview) => RouteOutcome::SeekPreview,
            Some(HandlerId::ViewerPreferences) => RouteOutcome::ViewerPreferences,
            None => RouteOutcome::Reply(vec![error_event(INVALID_PAYLOAD_CODE, None)]),
        }
    }
}

impl Default for Router {
    fn default() -> Self {
        Self::new()
    }
}
