fn playback_msg(op: PlaybackOp) -> ClientMessage {
    typed(match op {
        PlaybackOp::Play => serde_json::json!({"type": "playback:play"}),
        PlaybackOp::Pause => serde_json::json!({"type": "playback:pause"}),
        PlaybackOp::Seek => serde_json::json!({"type": "playback:seek", "targetMs": 1000.0}),
        PlaybackOp::Rate => serde_json::json!({"type": "playback:rate", "playbackRate": 1.0}),
        PlaybackOp::LoopVideo => {
            serde_json::json!({"type": "playback:loop:video", "mode": "off"})
        }
        PlaybackOp::LoopPlaylist => {
            serde_json::json!({"type": "playback:loop:playlist", "mode": "off"})
        }
    })
}

#[test]
fn guest_playback_rejected_by_gate_before_any_handler() {
    // The gate (T10) runs before the handler table: a guest's playback
    // command answers `unauthorized` and never reaches a mutation, so no
    // room state can change. `route` is pure — the `Reply` outcome is the
    // whole story — which is exactly why the gate test lives here.
    let router = Router::new();
    for op in PlaybackOp::ALL {
        let msg = playback_msg(op);
        for session in [
            SessionKind::Room,
            SessionKind::Player,
            SessionKind::Control,
            SessionKind::Embed,
        ] {
            let RouteOutcome::Reply(events) =
                router.route(&msg, None, session, Role::Guest)
            else {
                panic!("guest {} must reply, not dispatch", op.message_type());
            };
            assert_eq!(events[0]["type"], "room:error");
            assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
        }
    }
}

#[test]
fn playback_seek_bucket_rate_limits_before_handler() {
    use crate::ratelimit::ws::PLAYBACK_SEEK_CELLS;

    let router = Router::new();
    let msg = playback_msg(PlaybackOp::Seek);
    let key = RoomUser::new("room-a", "user-1");
    for _ in 0..PLAYBACK_SEEK_CELLS {
        assert_eq!(
            router.route(&msg, Some(&key), SessionKind::Room, Role::Owner),
            RouteOutcome::Playback(PlaybackOp::Seek)
        );
    }
    let RouteOutcome::Reply(denied) =
        router.route(&msg, Some(&key), SessionKind::Room, Role::Owner)
    else {
        panic!("exhausted playback:seek bucket must reply");
    };
    assert_eq!(denied[0]["payload"]["code"], RATE_LIMITED_CODE);
    assert!(denied[0]["payload"]["retryAfterMs"].is_number());
}

#[test]
fn playlist_preview_routes_and_buckets_before_handler() {
    use crate::ratelimit::ws::PLAYLIST_PREVIEW_CELLS;

    let router = Router::new();
    let msg = typed(serde_json::json!({
        "type": "playlist:preview",
        "url": "https://example.com/x.m3u8",
    }));
    assert_eq!(
        HandlerId::for_message(&msg),
        Some(HandlerId::PlaylistPreview)
    );
    // Gate first: guests never reach the preview.
    let RouteOutcome::Reply(events) =
        router.route(&msg, None, SessionKind::Room, Role::Guest)
    else {
        panic!("guest preview must nack, not dispatch");
    };
    assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
    // Owner passes the gate and the bucket, and routes to the preview.
    let key = RoomUser::new("room-a", "user-1");
    for _ in 0..PLAYLIST_PREVIEW_CELLS {
        assert!(matches!(
            router.route(&msg, Some(&key), SessionKind::Room, Role::Owner),
            RouteOutcome::PlaylistPreview
        ));
    }
    let RouteOutcome::Reply(denied) =
        router.route(&msg, Some(&key), SessionKind::Room, Role::Owner)
    else {
        panic!("exhausted preview bucket must reply");
    };
    assert_eq!(denied[0]["payload"]["code"], RATE_LIMITED_CODE);
}

#[test]
fn playlist_import_left_the_socket_for_rest() {
    use crate::realtime::dispatch::router::INVALID_PAYLOAD_CODE;

    // `playlist:import` moved to REST (`POST /api/rooms/{id}/playlist/import`):
    // it no longer parses on the socket, so every role gets
    // `invalid_payload` from the transport instead of a dispatch. The REST
    // auth decision is covered in tests/playlist_rest.rs.
    assert!(
        serde_json::from_value::<ClientMessage>(
            serde_json::json!({"type": "playlist:import", "previewId": "p1"})
        )
        .is_err()
    );
    let reply = error_event(INVALID_PAYLOAD_CODE, None);
    assert_eq!(reply["payload"]["code"], INVALID_PAYLOAD_CODE);
}

#[test]
fn signal_routes_for_guests_and_buckets_after_its_burst() {
    use crate::ratelimit::ws::{WEBRTC_SIGNAL_BATCH, WEBRTC_SIGNAL_CELLS};

    let router = Router::new();
    let msg = typed(serde_json::json!({
        "type": "local-media:webrtc:signal",
        "localMediaId": "550e8400-e29b-41d4-a716-446655440000",
        "targetUserId": "user-2",
        "signal": {"type": "offer"},
    }));
    assert_eq!(HandlerId::for_message(&msg), Some(HandlerId::Signal));
    // The bare legacy name no longer parses: it falls through to the
    // `invalid_payload` reply.
    assert!(
        serde_json::from_value::<ClientMessage>(serde_json::json!({"type": "webrtc:signal"}))
            .is_err()
    );
    // Guests pass the gate: signaling is not a mutation (L02).
    assert!(matches!(
        router.route(&msg, None, SessionKind::Room, Role::Guest),
        RouteOutcome::Signal
    ));
    let key = RoomUser::new("room-a", "user-1");
    let burst = WEBRTC_SIGNAL_CELLS / WEBRTC_SIGNAL_BATCH;
    for _ in 0..burst {
        assert!(matches!(
            router.route(&msg, Some(&key), SessionKind::Room, Role::Guest),
            RouteOutcome::Signal
        ));
    }
    let RouteOutcome::Reply(denied) =
        router.route(&msg, Some(&key), SessionKind::Room, Role::Guest)
    else {
        panic!("exhausted webrtc:signal bucket must reply");
    };
    assert_eq!(denied[0]["payload"]["code"], RATE_LIMITED_CODE);
    assert!(denied[0]["payload"]["retryAfterMs"].is_number());
}

#[test]
fn playlist_types_route_to_playlist_for_mutators() {
    let router = Router::new();
    for (value, name) in [
        (
            serde_json::json!({"type": "playlist:select"}),
            "playlist:select",
        ),
        (
            serde_json::json!({"type": "playlist:advance", "itemId": "i", "reason": "ended"}),
            "playlist:advance",
        ),
        (
            serde_json::json!({"type": "playlist:item:error", "itemId": "i", "error": "e"}),
            "playlist:item:error",
        ),
        (
            serde_json::json!({"type": "playlist:item:duration", "itemId": "i", "durationSeconds": 3.0}),
            "playlist:item:duration",
        ),
        (
            serde_json::json!({"type": "playlist:item:title", "itemId": "i", "title": "t"}),
            "playlist:item:title",
        ),
    ] {
        let msg = typed(value);
        assert_eq!(HandlerId::for_message(&msg), Some(HandlerId::Playlist));
        assert!(matches!(
            router.route(&msg, None, SessionKind::Room, Role::Moderator),
            RouteOutcome::Playlist
        ));
        assert!(matches!(
            router.route(&msg, None, SessionKind::Control, Role::Owner),
            RouteOutcome::Playlist
        ));
        // `playlist:advance` is reason-gated in the transport (a guest's
        // end-of-media report must reach the handler); every other type
        // still nacks guests here.
        if name == "playlist:advance" {
            assert!(matches!(
                router.route(&msg, None, SessionKind::Room, Role::Guest),
                RouteOutcome::Playlist
            ));
            continue;
        }
        let RouteOutcome::Reply(events) =
            router.route(&msg, None, SessionKind::Room, Role::Guest)
        else {
            panic!("{name} by guest must nack, not dispatch");
        };
        assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
    }
}

#[test]
fn removed_room_setting_messages_fail_parse() {
    let router = Router::new();
    // Room settings moved to `PATCH /api/rooms/{id}/settings`: the type no
    // longer parses, so no WS role — guest, owner, or otherwise — reaches a
    // handler for it anymore.
    assert!(
        serde_json::from_value::<ClientMessage>(
            serde_json::json!({"type": "room:youtube-iframe:set"})
        )
        .is_err()
    );
    // And the router itself is unreachable without a typed message: the
    // transport's parse-failure reply carries the code.
    let _ = router;
    let reply = error_event("invalid_payload", None);
    assert_eq!(reply["payload"]["code"], "invalid_payload");
}
