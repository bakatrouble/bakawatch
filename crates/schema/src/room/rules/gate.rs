//! Role gate for WS mutations.
//!
//! Pure predicates over ([`SessionKind`], [`Role`]): owner and moderator may
//! mutate, guests may not. `player` and `control` sessions are not
//! token-gated — the identity's room role decides, exactly like `room`
//! sessions. `embed` follows the `room` rule. Owner-only security ops stay
//! owner-only. Ownership transfer lives in
//! [`crate::room::rules::ownership`] and is untouched by this module.

use crate::room::Role;
use crate::shared::SessionKind;

/// `room:error` code for a message the sender's role may not send.
pub const UNAUTHORIZED_CODE: &str = "unauthorized";

/// Mutation class of a C2S message type: general mutations need owner or
/// moderator; security ops need the owner. `None` (via [`OpClass::for_message_type`]) is
/// not a mutation at all (`room:join`, unknown types) and is never gated —
/// except `playlist:advance`, whose `reason` splits permission out of the
/// router's reach (see [`authorize_advance`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpClass {
    /// Playback, playlist, presence, local-media, import/preview.
    Mutate,
}

impl OpClass {
    /// Classify a C2S message type. Returns `None` for `room:join` and for
    /// unknown types, which the router nacks with `invalid_payload` as today.
    /// `playlist:advance` is also `None`: its `reason` field splits
    /// permission (`skip` needs [`can_mutate`], `ended` is open to every
    /// role), which the router cannot see, so [`authorize_advance`] runs in
    /// the transport instead.
    #[must_use]
    pub fn for_message_type(msg_type: &str) -> Option<OpClass> {
        match msg_type {
            // Playback state; playlist state, preview, and import
            // (owner/moderator only); preferences and local-media relay
            // chunks/ready. `playlist:advance` is reason-gated in the transport
            // instead (see [`authorize_advance`]). The user-driven mutations
            // (add url, add local, reorder, remove, retry, import) moved to REST
            // and gate through `authorize_playlist_mutation`, which calls
            // [`can_mutate`] here. `participant:update` is not gated: it patches
            // only the sender's own presence entry (time, paused, loading), so
            // every joined viewer's state reaches the room.
            "playback:play"
            | "playback:pause"
            | "playback:seek"
            | "playback:rate"
            | "sponsorblock:cancel"
            | "sponsorblock:undo"
            | "playlist:item:error"
            | "playlist:item:duration"
            | "playlist:item:title"
            | "playlist:preview"
            | "seek:preview"
            | "viewer:media:preferences"
            | "local-media:chunk"
            | "local-media:ready" => Some(OpClass::Mutate),
            _ => None,
        }
    }
}

impl SessionKind {
    /// Whether `role` may send general mutations on a `session_kind` session.
    /// The session kind never matters: `player` and `control` carry no token and
    /// `embed` follows the `room` rule — only the identity's room role decides.
    #[must_use]
    pub fn can_mutate(self, role: Role) -> bool {
        matches!(role, Role::Owner | Role::Moderator)
    }
}

impl Role {
    /// Whether `role` may send `playlist:advance` with `reason`.
    ///
    /// The router cannot gate `playlist:advance` by role: `skip` needs the
    /// mutation permission while `ended` must reach the server from every
    /// joined member (each viewer's player reports end-of-media, including
    /// guests on the room/player/embed surfaces, and the server dedupes by
    /// item id). So the type is never role-gated in [`OpClass::for_message_type`], and this
    /// coarse predicate runs in the transport
    /// (`bakawatch_ws::inbound`) before dispatching to either backend — it is
    /// not the whole `ended` rule. The advance op itself additionally requires
    /// the room's own projection to have reached the item's known duration
    /// (minus tolerance), and only accepts an `ended` report for an unknown
    /// duration from a member with the mutation permission; anything else nacks
    /// `unauthorized` without changing state. Unknown reasons are rejected,
    /// never allowed.
    #[must_use]
    pub fn authorize_advance(self, reason: &str) -> bool {
        match reason {
            "skip" => (SessionKind::Room).can_mutate(self),
            "ended" => true,
            _ => false,
        }
    }
}

impl SessionKind {
    /// Whether (`session_kind`, `role`) may send `msg_type`. Non-mutating and
    /// unknown types are never gated here (`true`; unknown types still nack with
    /// `invalid_payload` in the router).
    #[must_use]
    pub fn authorize(self, role: Role, msg_type: &str) -> bool {
        match OpClass::for_message_type(msg_type) {
            None => true,
            Some(OpClass::Mutate) => self.can_mutate(role),
        }
    }
}
