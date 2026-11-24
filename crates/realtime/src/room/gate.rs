//! Role gate for WS mutations.
//!
//! Pure predicates over ([`SessionKind`], [`Role`]): owner and moderator may
//! mutate, guests may not. `player` and `control` sessions are not
//! token-gated — the identity's room role decides, exactly like `room`
//! sessions. `embed` follows the `room` rule. Owner-only security ops stay
//! owner-only. Ownership transfer (T05) lives in
//! [`crate::room::ownership`] and is untouched by this module.

use crate::dispatch::join::SessionKind;
use bakawatch_schema::room::Role;

/// `room:error` code for a message the sender's role may not send.
pub const UNAUTHORIZED_CODE: &str = "unauthorized";

/// Mutation class of a C2S message type: general mutations need owner or
/// moderator; security ops need the owner. `None` (via [`op_class_for`]) is
/// not a mutation at all (`room:join`, unknown types) and is never gated —
/// except `playlist:advance`, whose `reason` splits permission out of the
/// router's reach (see [`authorize_advance`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpClass {
    /// Playback, playlist, presence, local-media, import/preview.
    Mutate,
    /// WS-path room deletion (participant roles moved to REST).
    ManageSecurity,
}

/// Classify a C2S message type. Returns `None` for `room:join` and for
/// unknown types, which the router nacks with `invalid_payload` as today.
/// `playlist:advance` is also `None`: its `reason` field splits
/// permission (`skip` needs [`can_mutate`], `ended` is open to every
/// role), which the router cannot see, so [`authorize_advance`] runs in
/// the transport instead.
#[must_use]
pub fn op_class_for(msg_type: &str) -> Option<OpClass> {
    match msg_type {
        // Owner-only security op. `room:delete` over WS is
        // owner-only too: the admin path is `DELETE /api/rooms/{id}`,
        // so a moderator must never delete through the socket. Room settings
        // (passwords, default role, YouTube IFrame, display name, slug) live at
        // `PATCH /api/rooms/{id}/settings`, and participant roles live at
        // `PUT /api/rooms/{id}/participants/{userId}/role`; the removed
        // WS message types are unknown here and nack with `invalid_payload`.
        "room:delete" => Some(OpClass::ManageSecurity),
        // Playback state; playlist state, preview, and import
        // (owner/moderator only); preferences and local-media relay
        // chunks/ready/abr.
        // `playlist:select` stays Mutate-gated (defense in depth: the op
        // itself also rejects with `selection_locked`); `playlist:advance`
        // is reason-gated in the transport instead (see [`authorize_advance`]).
        // The user-driven mutations (add url, add local, reorder, rename,
        // remove, retry, import) moved to REST and gate through
        // `authorize_playlist_mutation`, which calls [`can_mutate`] here.
        // P2P signaling (`local-media:webrtc:signal`) is
        // deliberately NOT gated: it carries no room state, and a guest
        // viewer must be able to offer/answer to the provider or P2P never
        // starts (L02 deviation from this matrix). The signal handler still
        // checks that the target is a participant of the same room.
        // `participant:update` is not gated: it patches only the sender's own
        // presence entry (time, paused, loading), so every joined viewer's state
        // reaches the room.
        "playback:play"
        | "playback:pause"
        | "playback:seek"
        | "playback:rate"
        | "playback:loop:video"
        | "sponsorblock:cancel"
        | "sponsorblock:undo"
        | "playlist:select"
        | "playlist:item:error"
        | "playlist:item:duration"
        | "playlist:item:title"
        | "playlist:preview"
        | "seek:preview"
        | "viewer:media:preferences"
        | "local-media:chunk"
        | "local-media:ready"
        | "local-media:abr:publish" => Some(OpClass::Mutate),
        _ => None,
    }
}

/// Whether `role` may send general mutations on a `session_kind` session.
/// The session kind never matters: `player` and `control` carry no token and
/// `embed` follows the `room` rule — only the identity's room role decides.
#[must_use]
pub fn can_mutate(_session_kind: SessionKind, role: Role) -> bool {
    matches!(role, Role::Owner | Role::Moderator)
}

/// Whether `role` may send `playlist:advance` with `reason`.
///
/// The router cannot gate `playlist:advance` by role: `skip` needs the
/// mutation permission while `ended` must reach the server from every
/// joined member (each viewer's player reports end-of-media, including
/// guests on the room/player/embed surfaces, and the server dedupes by
/// item id). So the type is never role-gated in [`op_class_for`], and this
/// coarse predicate runs in the transport
/// (`bakawatch_ws::inbound`) before dispatching to either backend — it is
/// not the whole `ended` rule. The advance op itself additionally requires
/// the room's own projection to have reached the item's known duration
/// (minus tolerance), and only accepts an `ended` report for an unknown
/// duration from a member with the mutation permission; anything else nacks
/// `unauthorized` without changing state. Unknown reasons are rejected,
/// never allowed.
#[must_use]
pub fn authorize_advance(role: Role, reason: &str) -> bool {
    match reason {
        "skip" => can_mutate(SessionKind::Room, role),
        "ended" => true,
        _ => false,
    }
}

/// Whether `role` may run the owner-only WS-path room deletion on a
/// `session_kind` session. Owner only, on every session kind.
#[must_use]
pub fn can_manage_security(_session_kind: SessionKind, role: Role) -> bool {
    matches!(role, Role::Owner)
}

/// Whether (`session_kind`, `role`) may send `msg_type`. Non-mutating and
/// unknown types are never gated here (`true`; unknown types still nack with
/// `invalid_payload` in the router).
#[must_use]
pub fn authorize(session_kind: SessionKind, role: Role, msg_type: &str) -> bool {
    match op_class_for(msg_type) {
        None => true,
        Some(OpClass::Mutate) => can_mutate(session_kind, role),
        Some(OpClass::ManageSecurity) => can_manage_security(session_kind, role),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSIONS: [SessionKind; 4] = [
        SessionKind::Room,
        SessionKind::Player,
        SessionKind::Control,
        SessionKind::Embed,
    ];
    const ROLES: [Role; 3] = [Role::Owner, Role::Moderator, Role::Guest];

    #[test]
    fn mutate_matrix_role_decides_on_every_session() {
        for session in SESSIONS {
            for role in ROLES {
                let want = !matches!(role, Role::Guest);
                assert_eq!(
                    can_mutate(session, role),
                    want,
                    "can_mutate({session:?}, {role:?})"
                );
                assert_eq!(
                    authorize(session, role, "playback:play"),
                    want,
                    "authorize({session:?}, {role:?}, playback:play)"
                );
            }
        }
    }

    #[test]
    fn security_matrix_owner_only_on_every_session() {
        for session in SESSIONS {
            for role in ROLES {
                let want = matches!(role, Role::Owner);
                assert_eq!(
                    can_manage_security(session, role),
                    want,
                    "can_manage_security({session:?}, {role:?})"
                );
            }
        }
    }

    #[test]
    fn owner_only_ops_reject_moderator() {
        let op = "room:delete";
        assert_eq!(op_class_for(op), Some(OpClass::ManageSecurity));
        assert!(!authorize(SessionKind::Room, Role::Moderator, op));
        assert!(authorize(SessionKind::Room, Role::Owner, op));
    }

    #[test]
    fn removed_room_setting_messages_are_unknown() {
        // The five WS room-setting messages (plus the slug upgrade) moved to
        // `PATCH /api/rooms/{id}/settings`, and participant roles moved to
        // `PUT /api/rooms/{id}/participants/{userId}/role`; the gate no
        // longer knows them, so they are never authorized here and nack
        // downstream.
        for op in [
            "room:password:set",
            "room:password:clear",
            "room:default-role:set",
            "room:youtube-iframe:set",
            "room:display-name:set",
            "room:slug:set",
            "participant:role:update",
        ] {
            assert_eq!(op_class_for(op), None, "{op}");
        }
    }

    #[test]
    fn advance_is_reason_gated_not_role_gated() {
        // The router cannot see the payload reason, so the type itself is
        // never role-gated; the transport enforces `authorize_advance`.
        assert_eq!(op_class_for("playlist:advance"), None);
        for session in SESSIONS {
            for role in ROLES {
                assert!(authorize(session, role, "playlist:advance"));
            }
        }
        // Skip needs the mutation permission on every session kind.
        assert!(authorize_advance(Role::Owner, "skip"));
        assert!(authorize_advance(Role::Moderator, "skip"));
        assert!(!authorize_advance(Role::Guest, "skip"));
        // Ended reports come from every joined member, guests included
        // (each viewer's player reports; the op dedupes by item id and
        // enforces the projection rule). This coarse gate stays
        // open; the op nacks uncorroborated reports as `unauthorized`.
        for role in ROLES {
            assert!(authorize_advance(role, "ended"), "{role:?} ended");
        }
        // Unknown reasons are never allowed.
        for role in ROLES {
            assert!(!authorize_advance(role, "bogus"), "{role:?} bogus");
            assert!(!authorize_advance(role, ""), "{role:?} empty");
        }
    }

    #[test]
    fn sponsor_cancel_and_undo_are_owner_or_moderator_only() {
        for msg_type in ["sponsorblock:cancel", "sponsorblock:undo"] {
            for session in [SessionKind::Room, SessionKind::Player] {
                assert!(
                    authorize(session, Role::Owner, msg_type),
                    "{msg_type} owner"
                );
                assert!(
                    authorize(session, Role::Moderator, msg_type),
                    "{msg_type} moderator"
                );
                assert!(
                    !authorize(session, Role::Guest, msg_type),
                    "{msg_type} guest"
                );
            }
        }
    }

    #[test]
    fn player_owner_may_mutate_and_control_needs_no_token() {
        // No token exists anywhere in this module: the pure (session, role)
        // pair is the whole input, so control/player authorize on role alone.
        assert!(authorize(
            SessionKind::Player,
            Role::Owner,
            "playback:pause"
        ));
        assert!(authorize(
            SessionKind::Player,
            Role::Moderator,
            "playlist:preview"
        ));
        assert!(authorize(
            SessionKind::Control,
            Role::Moderator,
            "playback:seek"
        ));
        assert!(!authorize(
            SessionKind::Control,
            Role::Guest,
            "playback:seek"
        ));
        assert!(!authorize(
            SessionKind::Player,
            Role::Guest,
            "playlist:select"
        ));
    }

    #[test]
    fn webrtc_signal_is_signaling_not_a_mutation() {
        // L02 deviation: guests must reach the provider or P2P never starts.
        let msg = "local-media:webrtc:signal";
        assert_eq!(op_class_for(msg), None, "{msg}");
        for session in SESSIONS {
            for role in ROLES {
                assert!(authorize(session, role, msg), "{session:?} {role:?} {msg}");
            }
        }
    }

    #[test]
    fn join_and_unknown_types_are_never_gated() {
        assert_eq!(op_class_for("room:join"), None);
        assert_eq!(op_class_for("unknown:type"), None);
        for session in SESSIONS {
            for role in ROLES {
                assert!(authorize(session, role, "room:join"));
                assert!(authorize(session, role, "unknown:type"));
            }
        }
    }

    #[test]
    fn presence_update_is_open_to_every_joined_member() {
        // Presence patches only the sender's own entry, so no role gate applies.
        assert_eq!(op_class_for("participant:update"), None);
    }

    #[test]
    fn every_mutating_table_type_is_classified() {
        let mutate = [
            "playback:play",
            "playback:pause",
            "playback:seek",
            "playback:rate",
            "playback:loop:video",
            "sponsorblock:cancel",
            "sponsorblock:undo",
            "playlist:select",
            "playlist:item:error",
            "playlist:item:duration",
            "playlist:item:title",
            "playlist:preview",
            "seek:preview",
            "viewer:media:preferences",
            "local-media:chunk",
            "local-media:ready",
            "local-media:abr:publish",
        ];
        for msg in mutate {
            assert_eq!(op_class_for(msg), Some(OpClass::Mutate), "{msg}");
        }
        let security = ["room:delete"];
        for msg in security {
            assert_eq!(op_class_for(msg), Some(OpClass::ManageSecurity), "{msg}");
        }
        // The room settings moved to `PATCH /api/rooms/{id}/settings` and
        // participant roles moved to
        // `PUT /api/rooms/{id}/participants/{userId}/role`: the removed WS
        // types classify as nothing here.
        for msg in [
            "room:password:set",
            "room:password:clear",
            "room:default-role:set",
            "room:youtube-iframe:set",
            "room:display-name:set",
            "room:slug:set",
            "participant:role:update",
        ] {
            assert_eq!(op_class_for(msg), None, "{msg}");
        }
    }
}
