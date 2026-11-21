#[test]
fn unknown_message_type_gets_invalid_payload() {
    let router = Router::new();
    let RouteOutcome::Reply(events) =
        router.route("unknown:type", None, SessionKind::Room, Role::Guest)
    else {
        panic!("unknown type must reply, not dispatch");
    };
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["type"], "room:error");
    assert_eq!(events[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
}

#[test]
fn join_routes_to_join_handler() {
    let router = Router::new();
    assert_eq!(router.handler_for("room:join"), Some(HandlerId::Join));
    assert!(matches!(
        router.route("room:join", None, SessionKind::Room, Role::Guest),
        RouteOutcome::Join
    ));
}

#[test]
fn seek_preview_routes_then_bucket_denies_after_burst() {
    // `seek:preview` is registered now: while the bucket allows, an
    // authorized sender routes to the handler; once the bucket is
    // exhausted the router answers `rate_limited` instead.
    let router = Router::new();
    assert_eq!(
        router.handler_for("seek:preview"),
        Some(HandlerId::SeekPreview)
    );
    let key = RoomUser::new("room-a", "user-1");
    for _ in 0..SEEK_PREVIEW_CELLS {
        assert_eq!(
            router.route("seek:preview", Some(&key), SessionKind::Room, Role::Owner),
            RouteOutcome::SeekPreview
        );
    }
    let RouteOutcome::Reply(denied) =
        router.route("seek:preview", Some(&key), SessionKind::Room, Role::Owner)
    else {
        panic!("exhausted bucket must reply");
    };
    assert_eq!(denied[0]["payload"]["code"], RATE_LIMITED_CODE);
    assert!(denied[0]["payload"]["retryAfterMs"].is_number());
}

#[test]
fn presence_handlers_route_for_mutators_and_reject_guests() {
    let router = Router::new();
    for (msg, outcome) in [
        ("participant:update", RouteOutcome::ParticipantUpdate),
        ("seek:preview", RouteOutcome::SeekPreview),
        ("viewer:media:preferences", RouteOutcome::ViewerPreferences),
    ] {
        assert_eq!(
            router.handler_for(msg),
            Some(match outcome {
                RouteOutcome::ParticipantUpdate => HandlerId::ParticipantUpdate,
                RouteOutcome::SeekPreview => HandlerId::SeekPreview,
                RouteOutcome::ViewerPreferences => HandlerId::ViewerPreferences,
                _ => unreachable!(),
            })
        );
        for role in [Role::Owner, Role::Moderator] {
            assert_eq!(router.route(msg, None, SessionKind::Room, role), outcome);
        }
        if msg == "participant:update" {
            // Presence is open to every joined member, guests included.
            assert_eq!(
                router.route(msg, None, SessionKind::Room, Role::Guest),
                outcome
            );
            continue;
        }
        let RouteOutcome::Reply(events) = router.route(msg, None, SessionKind::Room, Role::Guest)
        else {
            panic!("{msg} by guest must nack, not dispatch");
        };
        assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
    }
}

#[test]
fn future_handlers_register_generically() {
    let mut router = Router::new();
    router.register("playback:play", HandlerId::Join);
    assert_eq!(router.handler_for("playback:play"), Some(HandlerId::Join));
}

#[test]
fn guest_mutation_nacks_unauthorized() {
    let router = Router::new();
    for msg in ["playback:play", "playlist:select"] {
        let RouteOutcome::Reply(events) = router.route(msg, None, SessionKind::Room, Role::Guest)
        else {
            panic!("{msg} by guest must reply, not dispatch");
        };
        assert_eq!(events[0]["type"], "room:error");
        assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
    }
}

#[test]
fn owner_only_op_rejects_moderator_but_not_owner() {
    let router = Router::new();
    let RouteOutcome::Reply(denied) = router.route(
        "room:password:set",
        None,
        SessionKind::Room,
        Role::Moderator,
    ) else {
        panic!("moderator must not pass the security gate");
    };
    assert_eq!(denied[0]["payload"]["code"], UNAUTHORIZED_CODE);
    // Owner passes the gate and routes to the security handler.
    assert_eq!(
        router.route("room:password:set", None, SessionKind::Room, Role::Owner),
        RouteOutcome::RoomSecurity
    );
    assert_eq!(
        router.route("room:password:clear", None, SessionKind::Room, Role::Owner),
        RouteOutcome::RoomSecurity
    );
    assert_eq!(
        router.route(
            "room:default-role:set",
            None,
            SessionKind::Room,
            Role::Owner
        ),
        RouteOutcome::RoomSecurity
    );
    assert_eq!(
        router.route(
            "room:youtube-iframe:set",
            None,
            SessionKind::Room,
            Role::Owner
        ),
        RouteOutcome::RoomSecurity
    );
}

#[test]
fn youtube_iframe_set_is_owner_only_security() {
    let router = Router::new();
    assert_eq!(
        router.handler_for("room:youtube-iframe:set"),
        Some(HandlerId::RoomSecurity)
    );
    // Guests and moderators never reach the handler.
    for role in [Role::Guest, Role::Moderator] {
        let RouteOutcome::Reply(denied) =
            router.route("room:youtube-iframe:set", None, SessionKind::Room, role)
        else {
            panic!("{role:?} must not pass the security gate");
        };
        assert_eq!(denied[0]["payload"]["code"], UNAUTHORIZED_CODE);
    }
    // Owners route to the security handler.
    assert_eq!(
        router.route(
            "room:youtube-iframe:set",
            None,
            SessionKind::Room,
            Role::Owner
        ),
        RouteOutcome::RoomSecurity
    );
}

#[test]
fn display_name_routes_to_security_for_owner_and_moderator() {
    let router = Router::new();
    assert_eq!(
        router.handler_for("room:display-name:set"),
        Some(HandlerId::RoomSecurity)
    );
    // Owners and moderators reach the handler on every session kind.
    for session in [
        SessionKind::Room,
        SessionKind::Player,
        SessionKind::Control,
        SessionKind::Embed,
    ] {
        for role in [Role::Owner, Role::Moderator] {
            assert_eq!(
                router.route("room:display-name:set", None, session, role),
                RouteOutcome::RoomSecurity,
                "{session:?} {role:?}"
            );
        }
        // Guests never reach the handler.
        let RouteOutcome::Reply(denied) =
            router.route("room:display-name:set", None, session, Role::Guest)
        else {
            panic!("{session:?} guest must nack, not dispatch");
        };
        assert_eq!(denied[0]["payload"]["code"], UNAUTHORIZED_CODE);
    }
}

#[test]
fn slug_set_routes_to_slug_handler_for_owner_only() {
    let router = Router::new();
    assert_eq!(
        router.handler_for("room:slug:set"),
        Some(HandlerId::RoomSlugSet)
    );
    // Guests and moderators never reach the handler (the handler itself
    // additionally requires a session-account caller).
    for role in [Role::Guest, Role::Moderator] {
        let RouteOutcome::Reply(denied) =
            router.route("room:slug:set", None, SessionKind::Room, role)
        else {
            panic!("{role:?} must not pass the security gate");
        };
        assert_eq!(denied[0]["payload"]["code"], UNAUTHORIZED_CODE);
    }
    // Owners route to the slug handler on every session kind.
    for session in [
        SessionKind::Room,
        SessionKind::Player,
        SessionKind::Control,
        SessionKind::Embed,
    ] {
        assert_eq!(
            router.route("room:slug:set", None, session, Role::Owner),
            RouteOutcome::RoomSlugSet
        );
    }
}

#[test]
fn participant_role_update_is_owner_only_security() {
    let router = Router::new();
    assert_eq!(
        router.handler_for("participant:role:update"),
        Some(HandlerId::RoomSecurity)
    );
    // Guests and moderators never reach the handler.
    for role in [Role::Guest, Role::Moderator] {
        let RouteOutcome::Reply(denied) =
            router.route("participant:role:update", None, SessionKind::Room, role)
        else {
            panic!("{role:?} must not pass the security gate");
        };
        assert_eq!(denied[0]["payload"]["code"], UNAUTHORIZED_CODE);
    }
    // Owners route to the security handler on every session kind.
    for session in [
        SessionKind::Room,
        SessionKind::Player,
        SessionKind::Control,
        SessionKind::Embed,
    ] {
        assert_eq!(
            router.route("participant:role:update", None, session, Role::Owner),
            RouteOutcome::RoomSecurity
        );
    }
}

#[test]
fn local_file_add_routes_to_playlist_for_mutators() {
    // G04 registered `playlist:add:local` as a T12 playlist command, so
    // mutators dispatch while guests still nack `unauthorized`.
    let router = Router::new();
    assert_eq!(
        router.handler_for("playlist:add:local"),
        Some(HandlerId::Playlist)
    );
    for (session, role) in [
        (SessionKind::Player, Role::Owner),
        (SessionKind::Control, Role::Moderator),
        (SessionKind::Embed, Role::Moderator),
    ] {
        assert!(matches!(
            router.route("playlist:add:local", None, session, role),
            RouteOutcome::Playlist
        ));
    }
    let RouteOutcome::Reply(events) =
        router.route("playlist:add:local", None, SessionKind::Room, Role::Guest)
    else {
        panic!("guest add:local must nack, not dispatch");
    };
    assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
}

#[test]
fn playback_ops_route_for_owner_and_moderator() {
    let router = Router::new();
    for op in PlaybackOp::ALL {
        assert_eq!(
            router.handler_for(op.message_type()),
            Some(HandlerId::Playback(op)),
            "{}",
            op.message_type()
        );
        for session in [
            SessionKind::Room,
            SessionKind::Player,
            SessionKind::Control,
            SessionKind::Embed,
        ] {
            for role in [Role::Owner, Role::Moderator] {
                assert_eq!(
                    router.route(op.message_type(), None, session, role),
                    RouteOutcome::Playback(op),
                    "{:?} {session:?} {role:?}",
                    op.message_type()
                );
            }
        }
    }
}
