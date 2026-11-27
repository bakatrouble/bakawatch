use bakawatch_schema::room::Role;
use bakawatch_schema::room::rules::gate::*;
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
        assert_eq!(OpClass::for_message_type(op), None, "{op}");
    }
}

#[test]
fn advance_is_reason_gated_not_role_gated() {
    // The router cannot see the payload reason, so the type itself is
    // never role-gated; the transport enforces `authorize_advance`.
    assert_eq!(OpClass::for_message_type("playlist:advance"), None);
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
}

#[test]
fn join_and_unknown_types_are_never_gated() {
    assert_eq!(OpClass::for_message_type("room:join"), None);
    assert_eq!(OpClass::for_message_type("unknown:type"), None);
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
    assert_eq!(OpClass::for_message_type("participant:update"), None);
}

#[test]
fn every_mutating_table_type_is_classified() {
    let mutate = [
        "playback:play",
        "playback:pause",
        "playback:seek",
        "playback:rate",
        "sponsorblock:cancel",
        "sponsorblock:undo",
        "playlist:item:error",
        "playlist:item:duration",
        "playlist:item:title",
        "playlist:preview",
        "seek:preview",
        "viewer:media:preferences",
        "local-media:chunk",
        "local-media:ready",
    ];
    for msg in mutate {
        assert_eq!(
            OpClass::for_message_type(msg),
            Some(OpClass::Mutate),
            "{msg}"
        );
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
        assert_eq!(OpClass::for_message_type(msg), None, "{msg}");
    }
}
