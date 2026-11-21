#[test]
fn guest_playback_rejected_by_gate_before_any_handler() {
    // The gate (T10) runs before the handler table: a guest's playback
    // command answers `unauthorized` and never reaches a mutation, so no
    // room state can change. `route` is pure — the `Reply` outcome is the
    // whole story — which is exactly why the gate test lives here.
    let router = Router::new();
    for op in PlaybackOp::ALL {
        for session in [
            SessionKind::Room,
            SessionKind::Player,
            SessionKind::Control,
            SessionKind::Embed,
        ] {
            let RouteOutcome::Reply(events) =
                router.route(op.message_type(), None, session, Role::Guest)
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
    let key = RoomUser::new("room-a", "user-1");
    for _ in 0..PLAYBACK_SEEK_CELLS {
        assert_eq!(
            router.route("playback:seek", Some(&key), SessionKind::Room, Role::Owner),
            RouteOutcome::Playback(PlaybackOp::Seek)
        );
    }
    let RouteOutcome::Reply(denied) =
        router.route("playback:seek", Some(&key), SessionKind::Room, Role::Owner)
    else {
        panic!("exhausted playback:seek bucket must reply");
    };
    assert_eq!(denied[0]["payload"]["code"], RATE_LIMITED_CODE);
    assert!(denied[0]["payload"]["retryAfterMs"].is_number());
}

#[test]
fn playlist_preview_routes_and_buckets_before_handler() {
    use crate::ratelimit::ws::PLAYLIST_PREVIEW_CELLS;
    use crate::realtime::playlist_preview::PREVIEW_MESSAGE_TYPE;

    let router = Router::new();
    assert_eq!(
        router.handler_for(PREVIEW_MESSAGE_TYPE),
        Some(HandlerId::PlaylistPreview)
    );
    // Gate first: guests never reach the preview.
    let RouteOutcome::Reply(events) =
        router.route(PREVIEW_MESSAGE_TYPE, None, SessionKind::Room, Role::Guest)
    else {
        panic!("guest preview must nack, not dispatch");
    };
    assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
    // Owner passes the gate and the bucket, and routes to the preview.
    let key = RoomUser::new("room-a", "user-1");
    for _ in 0..PLAYLIST_PREVIEW_CELLS {
        assert!(matches!(
            router.route(
                PREVIEW_MESSAGE_TYPE,
                Some(&key),
                SessionKind::Room,
                Role::Owner
            ),
            RouteOutcome::PlaylistPreview
        ));
    }
    let RouteOutcome::Reply(denied) = router.route(
        PREVIEW_MESSAGE_TYPE,
        Some(&key),
        SessionKind::Room,
        Role::Owner,
    ) else {
        panic!("exhausted preview bucket must reply");
    };
    assert_eq!(denied[0]["payload"]["code"], RATE_LIMITED_CODE);
}

#[test]
fn playlist_import_routes_for_mutators_without_bucket() {
    use crate::realtime::playlist_import::IMPORT_MESSAGE_TYPE;

    let router = Router::new();
    assert_eq!(
        router.handler_for(IMPORT_MESSAGE_TYPE),
        Some(HandlerId::PlaylistImport)
    );
    // No WS bucket applies to the import (only the preview is
    // bucket-checked), so it routes straight to the handler.
    assert_eq!(rate_limit_kind_for(IMPORT_MESSAGE_TYPE), None);
    // Gate first: guests never reach the import.
    let RouteOutcome::Reply(events) =
        router.route(IMPORT_MESSAGE_TYPE, None, SessionKind::Room, Role::Guest)
    else {
        panic!("guest import must nack, not dispatch");
    };
    assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
    for session in [
        SessionKind::Room,
        SessionKind::Player,
        SessionKind::Control,
        SessionKind::Embed,
    ] {
        for role in [Role::Owner, Role::Moderator] {
            assert!(matches!(
                router.route(IMPORT_MESSAGE_TYPE, None, session, role),
                RouteOutcome::PlaylistImport
            ));
        }
    }
}

#[test]
fn signal_routes_for_guests_and_buckets_after_its_burst() {
    use crate::ratelimit::ws::{WEBRTC_SIGNAL_BATCH, WEBRTC_SIGNAL_CELLS};
    use crate::ws::signal::SIGNAL_MESSAGE_TYPE;

    let router = Router::new();
    assert_eq!(
        router.handler_for(SIGNAL_MESSAGE_TYPE),
        Some(HandlerId::Signal)
    );
    // The bare legacy name no longer routes: it falls through to the
    // `invalid_payload` reply below.
    assert_eq!(router.handler_for("webrtc:signal"), None);
    let RouteOutcome::Reply(rejected) =
        router.route("webrtc:signal", None, SessionKind::Room, Role::Guest)
    else {
        panic!("bare webrtc:signal must reply, not dispatch");
    };
    assert_eq!(rejected[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
    // Guests pass the gate: signaling is not a mutation (L02).
    assert!(matches!(
        router.route(SIGNAL_MESSAGE_TYPE, None, SessionKind::Room, Role::Guest),
        RouteOutcome::Signal
    ));
    let key = RoomUser::new("room-a", "user-1");
    let burst = WEBRTC_SIGNAL_CELLS / WEBRTC_SIGNAL_BATCH;
    for _ in 0..burst {
        assert!(matches!(
            router.route(
                SIGNAL_MESSAGE_TYPE,
                Some(&key),
                SessionKind::Room,
                Role::Guest
            ),
            RouteOutcome::Signal
        ));
    }
    let RouteOutcome::Reply(denied) = router.route(
        SIGNAL_MESSAGE_TYPE,
        Some(&key),
        SessionKind::Room,
        Role::Guest,
    ) else {
        panic!("exhausted webrtc:signal bucket must reply");
    };
    assert_eq!(denied[0]["payload"]["code"], RATE_LIMITED_CODE);
    assert!(denied[0]["payload"]["retryAfterMs"].is_number());
}

#[test]
fn playlist_types_route_to_playlist_for_mutators() {
    let router = Router::new();
    for msg in PLAYLIST_MESSAGE_TYPES {
        assert_eq!(router.handler_for(msg), Some(HandlerId::Playlist));
        assert!(matches!(
            router.route(msg, None, SessionKind::Room, Role::Moderator),
            RouteOutcome::Playlist
        ));
        assert!(matches!(
            router.route(msg, None, SessionKind::Control, Role::Owner),
            RouteOutcome::Playlist
        ));
        // `playlist:advance` is reason-gated in the transport (a guest's
        // end-of-media report must reach the handler); every other type
        // still nacks guests here.
        if msg == "playlist:advance" {
            assert!(matches!(
                router.route(msg, None, SessionKind::Room, Role::Guest),
                RouteOutcome::Playlist
            ));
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
fn site_admin_may_set_youtube_iframe_in_any_room() {
    let router = Router::new();
    // A site admin who is a guest in the room reaches the security handler.
    assert_eq!(
        router.route_as(
            "room:youtube-iframe:set",
            None,
            SessionKind::Room,
            Role::Guest,
            true
        ),
        RouteOutcome::RoomSecurity
    );
    // The admin grant covers only the YouTube setting: default role stays owner-only.
    let RouteOutcome::Reply(denied) = router.route_as(
        "room:default-role:set",
        None,
        SessionKind::Room,
        Role::Guest,
        true,
    ) else {
        panic!("site admin must not change the default join role as a guest");
    };
    assert_eq!(denied[0]["payload"]["code"], UNAUTHORIZED_CODE);
    // A non-admin guest is still refused.
    let RouteOutcome::Reply(denied) = router.route_as(
        "room:youtube-iframe:set",
        None,
        SessionKind::Room,
        Role::Guest,
        false,
    ) else {
        panic!("non-admin guest must not set the YouTube setting");
    };
    assert_eq!(denied[0]["payload"]["code"], UNAUTHORIZED_CODE);
}
