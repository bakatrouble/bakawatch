/// Parse a flat wire value into its typed message (the transport path).
fn typed(value: serde_json::Value) -> ClientMessage {
    serde_json::from_value(value).expect("valid client message")
}

fn join_msg() -> ClientMessage {
    typed(serde_json::json!({"type": "room:join", "roomId": "room-a"}))
}

#[test]
fn unknown_and_retired_types_fail_parse() {
    // Unknown and retired `type` values never reach the router: the parse
    // fails and the transport answers `room:error` / `invalid_payload`, the
    // same reply the old table fallthrough gave.
    for msg_type in [
        "unknown:type",
        "webrtc:signal",
        "room:password:set",
        "room:password:clear",
        "room:default-role:set",
        "room:youtube-iframe:set",
        "room:display-name:set",
        "room:slug:set",
        "participant:role:update",
        "playlist:add:url",
        "playlist:add:local",
        "playlist:reorder",
        "playlist:rename",
        "playlist:remove",
        "playlist:retry",
        "playlist:import",
    ] {
        assert!(
            serde_json::from_value::<ClientMessage>(
                serde_json::json!({"type": msg_type})
            )
            .is_err(),
            "{msg_type} must not parse"
        );
    }
    // The transport reply for a failed parse keeps today's code.
    let reply = error_event(INVALID_PAYLOAD_CODE, None);
    assert_eq!(reply["payload"]["code"], INVALID_PAYLOAD_CODE);
}

#[test]
fn join_routes_to_join_handler() {
    let router = Router::new();
    assert_eq!(
        HandlerId::for_message(&join_msg()),
        Some(HandlerId::Join)
    );
    assert!(matches!(
        router.route(&join_msg(), None, SessionKind::Room, Role::Guest),
        RouteOutcome::Join
    ));
}

#[test]
fn seek_preview_routes_then_bucket_denies_after_burst() {
    // `seek:preview` is routed while the bucket allows; once exhausted the
    // router answers `rate_limited` instead.
    let router = Router::new();
    let msg = typed(serde_json::json!({"type": "seek:preview", "active": false}));
    assert_eq!(
        HandlerId::for_message(&msg),
        Some(HandlerId::SeekPreview)
    );
    let key = RoomUser::new("room-a", "user-1");
    for _ in 0..SEEK_PREVIEW_CELLS {
        assert_eq!(
            router.route(&msg, Some(&key), SessionKind::Room, Role::Owner),
            RouteOutcome::SeekPreview
        );
    }
    let RouteOutcome::Reply(denied) =
        router.route(&msg, Some(&key), SessionKind::Room, Role::Owner)
    else {
        panic!("exhausted bucket must reply");
    };
    assert_eq!(denied[0]["payload"]["code"], RATE_LIMITED_CODE);
    assert!(denied[0]["payload"]["retryAfterMs"].is_number());
}

#[test]
fn presence_handlers_route_for_mutators_and_reject_guests() {
    let router = Router::new();
    for (value, outcome) in [
        (
            serde_json::json!({"type": "participant:update"}),
            RouteOutcome::ParticipantUpdate,
        ),
        (
            serde_json::json!({"type": "seek:preview", "active": false}),
            RouteOutcome::SeekPreview,
        ),
        (
            serde_json::json!({"type": "viewer:media:preferences"}),
            RouteOutcome::ViewerPreferences,
        ),
    ] {
        let msg = typed(value);
        assert_eq!(
            HandlerId::for_message(&msg),
            match outcome {
                RouteOutcome::ParticipantUpdate => Some(HandlerId::ParticipantUpdate),
                RouteOutcome::SeekPreview => Some(HandlerId::SeekPreview),
                RouteOutcome::ViewerPreferences => Some(HandlerId::ViewerPreferences),
                _ => unreachable!(),
            }
        );
        for role in [Role::Owner, Role::Moderator] {
            assert_eq!(
                router.route(&msg, None, SessionKind::Room, role),
                outcome
            );
        }
        if matches!(outcome, RouteOutcome::ParticipantUpdate) {
            // Presence is open to every joined member, guests included.
            assert_eq!(
                router.route(&msg, None, SessionKind::Room, Role::Guest),
                outcome
            );
            continue;
        }
        let RouteOutcome::Reply(events) =
            router.route(&msg, None, SessionKind::Room, Role::Guest)
        else {
            panic!("{} by guest must nack, not dispatch", msg.message_type());
        };
        assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
    }
}

#[test]
fn every_typed_variant_has_a_handler_or_a_transport_intercept() {
    // The enum replaces the string-keyed table: every variant either routes
    // to a handler or is intercepted by the transport before routing (and so
    // maps to `None` here). No variant may silently fall through.
    let variants = [
        typed(serde_json::json!({"type": "room:join"})),
        typed(serde_json::json!({"type": "room:delete"})),
        typed(serde_json::json!({"type": "playback:play"})),
        typed(serde_json::json!({"type": "playback:pause"})),
        typed(serde_json::json!({"type": "playback:seek", "targetMs": 1000.0})),
        typed(serde_json::json!({"type": "playback:rate", "playbackRate": 1.0})),
        typed(serde_json::json!({"type": "playback:loop:video", "mode": "off"})),
        typed(serde_json::json!({"type": "playback:loop:playlist", "mode": "off"})),
        typed(serde_json::json!({"type": "playlist:select"})),
        typed(serde_json::json!({"type": "playlist:advance", "itemId": "item-1", "reason": "skip"})),
        typed(serde_json::json!({"type": "playlist:item:error", "itemId": "item-1", "error": "boom"})),
        typed(serde_json::json!({"type": "playlist:item:duration", "itemId": "item-1", "durationSeconds": 90.0})),
        typed(serde_json::json!({"type": "playlist:item:title", "itemId": "item-1", "title": "t"})),
        typed(serde_json::json!({"type": "playlist:preview", "url": "https://example.com/x.m3u8"})),
        typed(serde_json::json!({"type": "participant:update"})),
        typed(serde_json::json!({"type": "seek:preview", "active": false})),
        typed(serde_json::json!({"type": "viewer:media:preferences"})),
        typed(serde_json::json!({"type": "local-media:chunk", "requestId": "r1"})),
        typed(serde_json::json!({"type": "local-media:ready", "localMediaId": "m1"})),
        typed(serde_json::json!({"type": "local-media:abr:publish", "parentLocalMediaId": "m1", "durationSec": 10.0, "variants": []})),
        typed(serde_json::json!({"type": "viewer:remint"})),
        typed(serde_json::json!({"type": "local-media:webrtc:signal", "localMediaId": "m1", "targetUserId": "u2", "signal": {"type": "offer"}})),
    ];
    assert_eq!(variants.len(), 22, "one variant per client message");
    for msg in &variants {
        match msg {
            // Intercepted by the transport before routing.
            ClientMessage::RoomDelete(_)
            | ClientMessage::LocalMediaChunk(_)
            | ClientMessage::LocalMediaReady(_)
            | ClientMessage::LocalMediaAbrPublish(_)
            | ClientMessage::ViewerRemint(_) => {
                assert_eq!(HandlerId::for_message(msg), None, "{}", msg.message_type());
            }
            _ => {
                assert!(
                    HandlerId::for_message(msg).is_some(),
                    "{} must have a handler",
                    msg.message_type()
                );
            }
        }
    }
}

#[test]
fn guest_mutation_nacks_unauthorized() {
    let router = Router::new();
    for msg in [
        typed(serde_json::json!({"type": "playback:play"})),
        typed(serde_json::json!({"type": "playlist:select"})),
    ] {
        let RouteOutcome::Reply(events) =
            router.route(&msg, None, SessionKind::Room, Role::Guest)
        else {
            panic!("{} by guest must reply, not dispatch", msg.message_type());
        };
        assert_eq!(events[0]["type"], "room:error");
        assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
    }
}

#[test]
fn owner_only_op_rejects_moderator_but_not_owner() {
    // `room:delete` over WS stays owner-only at the gate; the transport
    // intercepts it before routing, so the router itself maps it to the
    // downstream `invalid_payload` nack for owners.
    let router = Router::new();
    let msg = typed(serde_json::json!({"type": "room:delete"}));
    let RouteOutcome::Reply(denied) =
        router.route(&msg, None, SessionKind::Room, Role::Moderator)
    else {
        panic!("moderator must not pass the security gate");
    };
    assert_eq!(denied[0]["payload"]["code"], UNAUTHORIZED_CODE);
    let RouteOutcome::Reply(events) =
        router.route(&msg, None, SessionKind::Room, Role::Owner)
    else {
        panic!("owner passes the gate to the downstream nack");
    };
    assert_eq!(events[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
}

#[test]
fn retired_socket_commands_fail_parse() {
    // The five WS room-setting messages (plus the slug upgrade) moved to
    // `PATCH /api/rooms/{id}/settings`, and participant roles moved to
    // `PUT /api/rooms/{id}/participants/{userId}/role`: none parses, so
    // every role gets `invalid_payload` from the transport instead of a
    // dispatch.
    for msg_type in [
        "room:password:set",
        "room:password:clear",
        "room:default-role:set",
        "room:youtube-iframe:set",
        "room:display-name:set",
        "room:slug:set",
        "participant:role:update",
    ] {
        assert!(
            serde_json::from_value::<ClientMessage>(serde_json::json!({"type": msg_type}))
                .is_err(),
            "{msg_type}"
        );
    }
}

#[test]
fn retired_playlist_mutations_fail_parse() {
    // add url, add local, reorder, rename, remove, and retry moved to REST:
    // none parses on the socket, so every role gets `invalid_payload`
    // instead of a dispatch.
    for (msg_type, fields) in [
        (
            "playlist:add:url",
            serde_json::json!({"url": "https://example.com/v.mp4"}),
        ),
        (
            "playlist:add:local",
            serde_json::json!({"localMediaId": "550e8400-e29b-41d4-a716-446655440000", "name": "n", "mimeType": "v", "sizeBytes": 1}),
        ),
        ("playlist:reorder", serde_json::json!({"from": 0, "to": 1})),
        (
            "playlist:rename",
            serde_json::json!({"itemId": "item-1", "name": "New"}),
        ),
        ("playlist:remove", serde_json::json!({"itemId": "item-1"})),
        ("playlist:retry", serde_json::json!({"itemId": "item-1"})),
        ("playlist:nope", serde_json::json!({})),
    ] {
        let mut value = fields;
        value
            .as_object_mut()
            .expect("fields object")
            .insert(
                "type".to_owned(),
                serde_json::Value::String(msg_type.to_owned()),
            );
        assert!(
            serde_json::from_value::<ClientMessage>(value).is_err(),
            "{msg_type} must not parse"
        );
    }
    // Malformed shapes of live commands fail too, like the old struct
    // decodes did.
    for (msg_type, fields) in [
        (
            "playlist:advance",
            serde_json::json!({"itemId": "item-1", "reason": "bogus"}),
        ),
        ("playlist:advance", serde_json::json!({"itemId": "item-1"})),
        ("playlist:item:error", serde_json::json!({"itemId": "item-1"})),
        (
            "playlist:item:duration",
            serde_json::json!({"itemId": "item-1", "durationSeconds": "long"}),
        ),
        ("playlist:item:title", serde_json::json!({"itemId": "item-1"})),
    ] {
        let mut value = fields;
        value
            .as_object_mut()
            .expect("fields object")
            .insert(
                "type".to_owned(),
                serde_json::Value::String(msg_type.to_owned()),
            );
        assert!(
            serde_json::from_value::<ClientMessage>(value).is_err(),
            "reject {msg_type}"
        );
    }
}

#[test]
fn playback_ops_route_for_owner_and_moderator() {
    let router = Router::new();
    for (value, op) in [
        (
            serde_json::json!({"type": "playback:play"}),
            PlaybackOp::Play,
        ),
        (
            serde_json::json!({"type": "playback:pause"}),
            PlaybackOp::Pause,
        ),
        (
            serde_json::json!({"type": "playback:seek", "targetMs": 1000.0}),
            PlaybackOp::Seek,
        ),
        (
            serde_json::json!({"type": "playback:rate", "playbackRate": 1.0}),
            PlaybackOp::Rate,
        ),
        (
            serde_json::json!({"type": "playback:loop:video", "mode": "off"}),
            PlaybackOp::LoopVideo,
        ),
        (
            serde_json::json!({"type": "playback:loop:playlist", "mode": "off"}),
            PlaybackOp::LoopPlaylist,
        ),
    ] {
        let msg = typed(value);
        assert_eq!(
            HandlerId::for_message(&msg),
            Some(HandlerId::Playback(op)),
            "{}",
            msg.message_type()
        );
        for session in [
            SessionKind::Room,
            SessionKind::Player,
            SessionKind::Control,
            SessionKind::Embed,
        ] {
            for role in [Role::Owner, Role::Moderator] {
                assert_eq!(
                    router.route(&msg, None, session, role),
                    RouteOutcome::Playback(op),
                    "{:?} {session:?} {role:?}",
                    msg.message_type()
                );
            }
        }
    }
}
