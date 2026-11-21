//! Message router: typed dispatch over [`ClientMessage`] (`PLAN.md` §2.3, T09).
//!
//! `room:join` and the six playback commands (T11) are matched here;
//! playlist handlers land in T12 through the same match. Messages that fail
//! the [`ClientMessage`] parse (unknown or retired `type` values) never reach
//! this router: the transport answers them with `room:error` /
//! `invalid_payload` directly. Every mutating §2.3 type is role-gated here
//! first (T10): unauthorized senders get `room:error` / `unauthorized`.
//!
//! Rate limits: the WS buckets from [`crate::ratelimit::ws`] (§2.7) are
//! checked in [`Router::route`] for the hot types below. A hot message that
//! passes its bucket routes to its handler; one that exhausts its bucket
//! ends in `rate_limited` — the mechanism runs before the handlers do.
//! [`RouteOutcome`] is the dispatch decision every transport acts on;
//! [`Router`] owns the WS buckets. Rate and gate checks live in [`checks`];
//! unit tests live in `tests`.

mod checks;
#[cfg(test)]
mod tests;

use serde_json::Value;

use crate::api::ws::schema::ClientMessage;
use crate::ratelimit::keys::RoomUser;
use crate::ratelimit::ws::WsRateLimits;
use crate::realtime::gate::{self, UNAUTHORIZED_CODE};
use crate::realtime::playback::PlaybackOp;
use crate::realtime::state::Role;
pub use checks::{INVALID_PAYLOAD_CODE, RATE_LIMITED_CODE, error_event, error_event_with_reason};

use super::join::SessionKind;

/// Which dispatch handler owns a message. `Join` is `room:join`;
/// `Playback` carries the playback command (T11). Playlist variants are the
/// T12 commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HandlerId {
    /// `room:join` (see [`super::join`]).
    Join,
    /// A playback command (see [`crate::realtime::playback`]).
    Playback(PlaybackOp),
    /// A T12 playlist command (see [`crate::realtime::playlist_cmd`]).
    Playlist,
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
    /// An L02 P2P signal (see [`crate::api::ws::signal`]).
    Signal,
}

impl HandlerId {
    /// Which dispatch handler a [`ClientMessage`] owns, if any.
    /// `room:delete` and the local-media provider messages have none: the
    /// transport intercepts them before routing.
    #[must_use]
    pub fn for_message(msg: &ClientMessage) -> Option<Self> {
        match msg {
            ClientMessage::RoomJoin(_) => Some(Self::Join),
            ClientMessage::PlaybackPlay(_) => Some(Self::Playback(PlaybackOp::Play)),
            ClientMessage::PlaybackPause(_) => Some(Self::Playback(PlaybackOp::Pause)),
            ClientMessage::PlaybackSeek(_) => Some(Self::Playback(PlaybackOp::Seek)),
            ClientMessage::PlaybackRate(_) => Some(Self::Playback(PlaybackOp::Rate)),
            ClientMessage::PlaybackLoopVideo(_) => Some(Self::Playback(PlaybackOp::LoopVideo)),
            ClientMessage::PlaybackLoopPlaylist(_) => {
                Some(Self::Playback(PlaybackOp::LoopPlaylist))
            }
            ClientMessage::PlaylistSelect(_)
            | ClientMessage::PlaylistAdvance(_)
            | ClientMessage::PlaylistItemError(_)
            | ClientMessage::PlaylistItemDuration(_)
            | ClientMessage::PlaylistItemTitle(_) => Some(Self::Playlist),
            ClientMessage::PlaylistPreview(_) => Some(Self::PlaylistPreview),
            ClientMessage::LocalMediaSignal(_) => Some(Self::Signal),
            ClientMessage::ParticipantUpdate(_) => Some(Self::ParticipantUpdate),
            ClientMessage::SeekPreview(_) => Some(Self::SeekPreview),
            ClientMessage::ViewerMediaPreferences(_) => Some(Self::ViewerPreferences),
            _ => None,
        }
    }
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
    /// op (resolving via T19 for first-play of imported items), persists,
    /// and fans out `room:snapshot`. The command is built from the typed
    /// message.
    Playlist,
    /// Run a T23 playlist preview: validate, enumerate flat, store, and
    /// reply `playlist:preview:result` on the sender's socket.
    PlaylistPreview,
    /// Run an L02 P2P signal: validate and forward to the target user's
    /// socket only. Signaling is never gated (see [`crate::realtime::gate`]);
    /// the WS bucket above still applies.
    Signal,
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

/// Typed message → handler dispatch plus the WS bucket check.
#[derive(Debug)]
pub struct Router {
    limits: WsRateLimits,
}

impl Router {
    /// Router with empty WS buckets (per-`(room, user)` spend starts at zero).
    #[must_use]
    pub fn new() -> Self {
        Self {
            limits: WsRateLimits::new(),
        }
    }

    /// Route one inbound message. Hot types are bucket-checked first (needs
    /// the sender's `(room, user)` key; without a key no check is possible
    /// and the message flows on). Every mutating type in the §2.3 table is
    /// then role-gated in this one place (T10): unauthorized senders get
    /// `room:error` / `unauthorized`. Messages without a dispatch handler
    /// (`room:delete`, the local-media provider messages — all intercepted by
    /// the transport before routing) nack `invalid_payload`, like the old
    /// table's fallthrough. `room:join` is never gated.
    pub fn route(
        &self,
        msg: &ClientMessage,
        key: Option<&RoomUser>,
        session_kind: SessionKind,
        role: Role,
    ) -> RouteOutcome {
        if let (Some(kind), Some(key)) = (msg.rate_limit_kind(), key) {
            let check = self.limits.check(kind, key);
            if !check.allowed {
                let retry_ms = check.retry_after.as_millis().min(u128::from(u64::MAX)) as u64;
                // Bucket name + backoff only: the key holds room/user ids.
                tracing::debug!(bucket = ?kind, retry_after_ms = retry_ms, "ws rate limited");
                return RouteOutcome::Reply(vec![error_event(RATE_LIMITED_CODE, Some(retry_ms))]);
            }
        }
        let msg_type = msg.message_type();
        if !gate::authorize(session_kind, role, msg_type) {
            return RouteOutcome::Reply(vec![error_event(UNAUTHORIZED_CODE, None)]);
        }
        match HandlerId::for_message(msg) {
            Some(HandlerId::Join) => RouteOutcome::Join,
            Some(HandlerId::Playback(op)) => RouteOutcome::Playback(op),
            Some(HandlerId::Playlist) => RouteOutcome::Playlist,
            Some(HandlerId::PlaylistPreview) => RouteOutcome::PlaylistPreview,
            Some(HandlerId::Signal) => RouteOutcome::Signal,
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
