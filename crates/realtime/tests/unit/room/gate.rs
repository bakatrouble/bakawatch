use bakawatch_realtime::room::gate::*;
use bakawatch_schema::room::Role;
use bakawatch_schema::shared::SessionKind;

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
