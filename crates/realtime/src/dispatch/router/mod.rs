//! Message router: string dispatch over wire `type`.
//!
//! `room:join` and the six playback commands (T11) are matched here;
//! playlist handlers land in T12 through the same match. Messages that fail
//! the transport parse (unknown or removed `type` values) never reach
//! this router: the transport answers them with `room:error` /
//! `invalid_payload` directly. Every mutating type is role-gated here
//! first (T10): unauthorized senders get `room:error` / `unauthorized`.
//!
//! Rate limits: the WS buckets from `bakawatch-ratelimit` (`room`) are
//! checked in [`Router::route`] for the hot types below. A hot message that
//! passes its bucket routes to its handler; one that exhausts its bucket
//! ends in `rate_limited` — the mechanism runs before the handlers do.
//! [`RouteOutcome`] is the dispatch decision every transport acts on;
//! [`Router`] owns the WS buckets. Rate and gate checks live in [`checks`];
//! unit tests live in `tests`.

mod checks;

use serde_json::Value;

use crate::room::gate::{self, UNAUTHORIZED_CODE};
use bakawatch_ratelimit::room::{RoomLimits, RoomUser};
use bakawatch_schema::room::Role;
use bakawatch_schema::shared::PlaybackOp;
use bakawatch_schema::shared::SessionKind;
use bakawatch_schema::ws::MessageKind;
pub use checks::{INVALID_PAYLOAD_CODE, RATE_LIMITED_CODE, error_event, error_event_with_reason};
use governor::clock::{Clock, QuantaClock};

/// Which dispatch handler owns a message. `Join` is `room:join`;
/// `Playback` carries the playback command (T11). Playlist variants are the
/// T12 commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HandlerId {
    /// `room:join` (see [`super::join`]).
    Join,
    /// A playback command (see [`crate::room::playback`]).
    Playback(PlaybackOp),
    /// A T12 playlist command (see [`crate::playlist::cmd`]).
    Playlist,
    /// `participant:update` presence heartbeat (see
    /// [`crate::room::presence`]): the sender's entry absorbs the
    /// heartbeat and the room gets `presence:batch`.
    ParticipantUpdate,
    /// `seek:preview` live seek indicator (see
    /// [`crate::room::presence`]): sets/clears
    /// `playback.seekPreview` and fans out `room:control`.
    SeekPreview,
    /// `cursor:point` shared pointer (see [`crate::room::presence`]): sets or
    /// clears the sender's `playback.pointers` entry and fans out `room:control`.
    CursorPoint,
    /// `viewer:media:preferences` per-viewer per-item choice (see
    /// [`crate::room::presence`]): stored on the sender's entry, no
    /// fan-out; success answers nothing directly.
    ViewerPreferences,
    /// A T23 playlist preview (see [`crate::playlist::preview`]).
    PlaylistPreview,
    /// An L02 P2P signal (see `bakawatch_ws::signal`).
    Signal,
}

impl HandlerId {
    /// Which dispatch handler a wire `type` owns, if any.
    /// `room:delete` and the local-media provider messages have none: the
    /// transport intercepts them before routing.
    #[must_use]
    pub fn for_message_type(msg_type: &str) -> Option<Self> {
        match msg_type {
            "room:join" => Some(Self::Join),
            "playback:play" => Some(Self::Playback(PlaybackOp::Play)),
            "playback:pause" => Some(Self::Playback(PlaybackOp::Pause)),
            "playback:seek" => Some(Self::Playback(PlaybackOp::Seek)),
            "playback:rate" => Some(Self::Playback(PlaybackOp::Rate)),
            "sponsorblock:cancel" => Some(Self::Playback(PlaybackOp::SponsorCancel)),
            "sponsorblock:undo" => Some(Self::Playback(PlaybackOp::SponsorUndo)),
            "playlist:select"
            | "playlist:advance"
            | "playlist:item:error"
            | "playlist:item:duration"
            | "playlist:item:title" => Some(Self::Playlist),
            "playlist:preview" => Some(Self::PlaylistPreview),
            "local-media:webrtc:signal" => Some(Self::Signal),
            "participant:update" => Some(Self::ParticipantUpdate),
            "seek:preview" => Some(Self::SeekPreview),
            "cursor:point" => Some(Self::CursorPoint),
            "viewer:media:preferences" => Some(Self::ViewerPreferences),
            _ => None,
        }
    }
}

/// What [`Router::route`] decided for one inbound message.
#[derive(Clone, Debug, PartialEq)]
pub enum RouteOutcome {
    /// Run the `room:join` flow (needs the store + config; see
    /// [`super::store_join`]).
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
    /// socket only. Signaling is never gated (see [`crate::room::gate`]);
    /// the WS bucket above still applies.
    Signal,
    /// Run `participant:update`: patch the sender's presence fields,
    /// persist, and fan out `presence:batch` to the room.
    ParticipantUpdate,
    /// Run `seek:preview`: set/clear `playback.seekPreview`, persist, and
    /// fan out `room:control`. The playback anchor never moves.
    SeekPreview,
    /// Run `cursor:point`: set/clear the sender's `playback.pointers` entry and
    /// fan out `room:control`. The playback anchor never moves.
    CursorPoint,
    /// Run `viewer:media:preferences`: store the sender's per-item choice
    /// (validated against the playlist, bounded), persist, answer nothing.
    ViewerPreferences,
    /// Reply immediately with these S2C events (fan them out as-is).
    Reply(Vec<Value>),
}

/// Typed message → handler dispatch plus the WS bucket check.
#[derive(Debug)]
pub struct Router<C: Clock = QuantaClock> {
    limits: RoomLimits<C>,
}

impl Router<QuantaClock> {
    /// Router with empty WS buckets (per-`(room, user)` spend starts at zero),
    /// timed by the wall clock.
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(RoomLimits::new())
    }
}

impl<C: Clock> Router<C> {
    /// Router over the given WS buckets. Tests pass buckets timed by a fake
    /// clock so a burst cannot refill while it runs.
    #[must_use]
    pub fn with_limits(limits: RoomLimits<C>) -> Self {
        Self { limits }
    }

    /// The WS buckets this router checks. `room:join` attempts spend from the
    /// same buckets, inside the join flow.
    #[must_use]
    pub fn limits(&self) -> &RoomLimits<C> {
        &self.limits
    }

    /// Route one inbound message. Hot types are bucket-checked first (needs
    /// the sender's `(room, user)` key; without a key no check is possible
    /// and the message flows on). Every mutating type in the table is
    /// then role-gated in this one place (T10): unauthorized senders get
    /// `room:error` / `unauthorized`. Messages without a dispatch handler
    /// (`room:delete`, the local-media provider messages — all intercepted by
    /// the transport before routing) nack `invalid_payload`.
    /// `room:join` is never gated.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "retry backoff clamped to u64 range above."
    )]
    pub fn route(
        &self,
        msg_type: &str,
        rate_limit_kind: Option<MessageKind>,
        key: Option<&RoomUser>,
        session_kind: SessionKind,
        role: Role,
    ) -> RouteOutcome {
        if let (Some(kind), Some(key)) = (rate_limit_kind, key) {
            let check = self.limits.check(kind, key);
            if !check.allowed {
                let retry_ms = check.retry_after.as_millis().min(u128::from(u64::MAX)) as u64;
                // Bucket name + backoff only: the key holds room/user ids.
                tracing::debug!(bucket = ?kind, retry_after_ms = retry_ms, "ws rate limited");
                return RouteOutcome::Reply(vec![error_event(RATE_LIMITED_CODE, Some(retry_ms))]);
            }
        }
        if !gate::authorize(session_kind, role, msg_type) {
            return RouteOutcome::Reply(vec![error_event(UNAUTHORIZED_CODE, None)]);
        }
        match HandlerId::for_message_type(msg_type) {
            Some(HandlerId::Join) => RouteOutcome::Join,
            Some(HandlerId::Playback(op)) => RouteOutcome::Playback(op),
            Some(HandlerId::Playlist) => RouteOutcome::Playlist,
            Some(HandlerId::PlaylistPreview) => RouteOutcome::PlaylistPreview,
            Some(HandlerId::Signal) => RouteOutcome::Signal,
            Some(HandlerId::ParticipantUpdate) => RouteOutcome::ParticipantUpdate,
            Some(HandlerId::SeekPreview) => RouteOutcome::SeekPreview,
            Some(HandlerId::CursorPoint) => RouteOutcome::CursorPoint,
            Some(HandlerId::ViewerPreferences) => RouteOutcome::ViewerPreferences,
            None => RouteOutcome::Reply(vec![error_event(INVALID_PAYLOAD_CODE, None)]),
        }
    }
}

impl Default for Router<QuantaClock> {
    fn default() -> Self {
        Self::new()
    }
}
