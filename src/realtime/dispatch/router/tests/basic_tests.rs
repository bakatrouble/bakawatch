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
    // `room:delete` over WS stays owner-only at the gate; the router itself
    // has no handler for it (the transport handles it before routing), so
    // every role nacks downstream with `invalid_payload`.
    let router = Router::new();
    let RouteOutcome::Reply(denied) = router.route(
        "room:delete",
        None,
        SessionKind::Room,
        Role::Moderator,
    ) else {
        panic!("moderator must not pass the security gate");
    };
    assert_eq!(denied[0]["payload"]["code"], UNAUTHORIZED_CODE);
    // Owner passes the gate; without a router handler the outcome is the
    // downstream `invalid_payload` nack.
    let RouteOutcome::Reply(events) = router.route(
        "room:delete",
        None,
        SessionKind::Room,
        Role::Owner,
    ) else {
        panic!("owner passes the gate to the downstream nack");
    };
    assert_eq!(events[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
}

#[test]
fn removed_room_setting_messages_route_to_invalid_payload() {
    let router = Router::new();
    // The five WS room-setting messages (plus the slug upgrade) moved to
    // `PATCH /api/rooms/{id}/settings`, and participant roles moved to
    // `PUT /api/rooms/{id}/participants/{userId}/role`: the router has no
    // handler for them, so even owners get `invalid_payload`.
    for msg_type in [
        "room:password:set",
        "room:password:clear",
        "room:default-role:set",
        "room:youtube-iframe:set",
        "room:display-name:set",
        "room:slug:set",
        "participant:role:update",
    ] {
        assert_eq!(router.handler_for(msg_type), None, "{msg_type}");
        let RouteOutcome::Reply(events) =
            router.route(msg_type, None, SessionKind::Room, Role::Owner)
        else {
            panic!("{msg_type} must nack, not dispatch");
        };
        assert_eq!(events[0]["type"], "room:error");
        assert_eq!(events[0]["payload"]["code"], "invalid_payload");
    }
}

#[test]
fn retired_participant_role_update_routes_to_invalid_payload() {
    let router = Router::new();
    // `participant:role:update` moved to
    // `PUT /api/rooms/{id}/participants/{userId}/role`: the router has no
    // handler for it, so every role gets `invalid_payload` instead of a
    // dispatch.
    assert_eq!(router.handler_for("participant:role:update"), None);
    for role in [Role::Owner, Role::Moderator, Role::Guest] {
        let RouteOutcome::Reply(events) =
            router.route("participant:role:update", None, SessionKind::Room, role)
        else {
            panic!("{role:?} participant:role:update must nack, not dispatch");
        };
        assert_eq!(events[0]["type"], "room:error");
        assert_eq!(events[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
    }
}

#[test]
fn retired_playlist_mutations_are_no_longer_socket_commands() {
    use crate::realtime::dispatch::router::INVALID_PAYLOAD_CODE;

    // add url, add local, reorder, rename, remove, and retry moved to REST:
    // the socket no longer registers them, so every role gets
    // `invalid_payload` instead of a dispatch.
    let router = Router::new();
    for msg_type in [
        "playlist:add:url",
        "playlist:add:local",
        "playlist:reorder",
        "playlist:rename",
        "playlist:remove",
        "playlist:retry",
    ] {
        assert_eq!(router.handler_for(msg_type), None, "{msg_type}");
        for role in [Role::Owner, Role::Moderator, Role::Guest] {
            let RouteOutcome::Reply(events) =
                router.route(msg_type, None, SessionKind::Room, role)
            else {
                panic!("{role:?} {msg_type} must nack, not dispatch");
            };
            assert_eq!(events[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
        }
    }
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
