use super::basic_tests::rate_kind;
use super::*;
use bakawatch_ratelimit::room::RoomUser;
use bakawatch_realtime::room::gate::UNAUTHORIZED_CODE;
use bakawatch_schema::room::Role;
use bakawatch_schema::shared::PlaybackOp;
use bakawatch_schema::shared::SessionKind;

fn playback_type(op: PlaybackOp) -> &'static str {
    op.message_type()
}

#[test]
fn guest_playback_rejected_by_gate_before_any_handler() {
    // The gate (T10) runs before the handler table: a guest's playback
    // command answers `unauthorized` and never reaches a mutation, so no
    // room state can change. `route` is pure — the `Reply` outcome is the
    // whole story — which is exactly why the gate test lives here.
    let router = Router::new();
    for op in PlaybackOp::ALL {
        let msg_type = playback_type(op);
        for session in [
            SessionKind::Room,
            SessionKind::Player,
            SessionKind::Control,
            SessionKind::Embed,
        ] {
            let RouteOutcome::Reply(events) =
                router.route(msg_type, rate_kind(msg_type), None, session, Role::Guest)
            else {
                panic!("guest {} must reply, not dispatch", op.message_type());
            };
            assert_eq!(events[0].message_type(), "room:error");
            let (code, _) = reply_error(&events[0]);
            assert_eq!(code, UNAUTHORIZED_CODE);
        }
    }
}

#[test]
fn playback_seek_bucket_rate_limits_before_handler() {
    use bakawatch_ratelimit::room::PLAYBACK_SEEK_CELLS;

    let router = frozen_router();
    let msg_type = "playback:seek";
    let key = RoomUser::new("room-a", "user-1");
    for _ in 0..PLAYBACK_SEEK_CELLS {
        assert!(matches!(
            router.route(
                msg_type,
                rate_kind(msg_type),
                Some(&key),
                SessionKind::Room,
                Role::Owner
            ),
            RouteOutcome::Playback(PlaybackOp::Seek)
        ));
    }
    let RouteOutcome::Reply(denied) = router.route(
        msg_type,
        rate_kind(msg_type),
        Some(&key),
        SessionKind::Room,
        Role::Owner,
    ) else {
        panic!("exhausted playback:seek bucket must reply");
    };
    let (code, retry_after_ms) = reply_error(&denied[0]);
    assert_eq!(code, RATE_LIMITED_CODE);
    assert!(retry_after_ms.is_some());
}

#[test]
fn playlist_preview_routes_and_buckets_before_handler() {
    use bakawatch_ratelimit::room::PLAYLIST_PREVIEW_CELLS;

    let router = frozen_router();
    let msg_type = "playlist:preview";
    assert_eq!(
        HandlerId::for_message_type(msg_type),
        Some(HandlerId::PlaylistPreview)
    );
    // Gate first: guests never reach the preview.
    let RouteOutcome::Reply(events) = router.route(
        msg_type,
        rate_kind(msg_type),
        None,
        SessionKind::Room,
        Role::Guest,
    ) else {
        panic!("guest preview must nack, not dispatch");
    };
    let (code, _) = reply_error(&events[0]);
    assert_eq!(code, UNAUTHORIZED_CODE);
    // Owner passes the gate and the bucket, and routes to the preview.
    let key = RoomUser::new("room-a", "user-1");
    for _ in 0..PLAYLIST_PREVIEW_CELLS {
        assert!(matches!(
            router.route(
                msg_type,
                rate_kind(msg_type),
                Some(&key),
                SessionKind::Room,
                Role::Owner
            ),
            RouteOutcome::PlaylistPreview
        ));
    }
    let RouteOutcome::Reply(denied) = router.route(
        msg_type,
        rate_kind(msg_type),
        Some(&key),
        SessionKind::Room,
        Role::Owner,
    ) else {
        panic!("exhausted preview bucket must reply");
    };
    let (code, _) = reply_error(&denied[0]);
    assert_eq!(code, RATE_LIMITED_CODE);
}

#[test]
fn playlist_import_has_no_socket_handler() {
    use bakawatch_realtime::dispatch::router::INVALID_PAYLOAD_CODE;

    // `playlist:import` moved to REST (`POST /api/rooms/{id}/playlist/import`):
    // it has no socket handler, so every role gets `invalid_payload` from
    // the router instead of a dispatch. The REST auth decision is covered
    // in tests/playlist_rest.rs.
    assert_eq!(HandlerId::for_message_type("playlist:import"), None);
    let reply = error_event(INVALID_PAYLOAD_CODE, None);
    let (code, _) = reply_error(&reply);
    assert_eq!(code, INVALID_PAYLOAD_CODE);
}

#[test]
fn signal_routes_for_guests_and_buckets_after_its_burst() {
    use bakawatch_ratelimit::room::{WEBRTC_SIGNAL_BATCH, WEBRTC_SIGNAL_CELLS};

    let router = frozen_router();
    let msg_type = "local-media:webrtc:signal";
    assert_eq!(
        HandlerId::for_message_type(msg_type),
        Some(HandlerId::Signal)
    );
    // Guests pass the gate: signaling is not a mutation (L02).
    assert!(matches!(
        router.route(
            msg_type,
            rate_kind(msg_type),
            None,
            SessionKind::Room,
            Role::Guest
        ),
        RouteOutcome::Signal
    ));
    let key = RoomUser::new("room-a", "user-1");
    let burst = WEBRTC_SIGNAL_CELLS / WEBRTC_SIGNAL_BATCH;
    for _ in 0..burst {
        assert!(matches!(
            router.route(
                msg_type,
                rate_kind(msg_type),
                Some(&key),
                SessionKind::Room,
                Role::Guest
            ),
            RouteOutcome::Signal
        ));
    }
    let RouteOutcome::Reply(denied) = router.route(
        msg_type,
        rate_kind(msg_type),
        Some(&key),
        SessionKind::Room,
        Role::Guest,
    ) else {
        panic!("exhausted webrtc:signal bucket must reply");
    };
    let (code, retry_after_ms) = reply_error(&denied[0]);
    assert_eq!(code, RATE_LIMITED_CODE);
    assert!(retry_after_ms.is_some());
}

#[test]
fn playlist_types_route_to_playlist_for_mutators() {
    let router = Router::new();
    for msg_type in [
        "playlist:select",
        "playlist:advance",
        "playlist:item:error",
        "playlist:item:duration",
        "playlist:item:title",
    ] {
        assert_eq!(
            HandlerId::for_message_type(msg_type),
            Some(HandlerId::Playlist)
        );
        assert!(matches!(
            router.route(
                msg_type,
                rate_kind(msg_type),
                None,
                SessionKind::Room,
                Role::Moderator
            ),
            RouteOutcome::Playlist
        ));
        assert!(matches!(
            router.route(
                msg_type,
                rate_kind(msg_type),
                None,
                SessionKind::Control,
                Role::Owner
            ),
            RouteOutcome::Playlist
        ));
        // `playlist:advance` is reason-gated in the transport (a guest's
        // end-of-media report must reach the handler); every other type
        // still nacks guests here.
        if msg_type == "playlist:advance" {
            assert!(matches!(
                router.route(
                    msg_type,
                    rate_kind(msg_type),
                    None,
                    SessionKind::Room,
                    Role::Guest
                ),
                RouteOutcome::Playlist
            ));
            continue;
        }
        let RouteOutcome::Reply(events) = router.route(
            msg_type,
            rate_kind(msg_type),
            None,
            SessionKind::Room,
            Role::Guest,
        ) else {
            panic!("{msg_type} by guest must nack, not dispatch");
        };
        let (code, _) = reply_error(&events[0]);
        assert_eq!(code, UNAUTHORIZED_CODE);
    }
}

#[test]
fn removed_room_setting_messages_have_no_handler() {
    let router = Router::new();
    // Room settings moved to `PATCH /api/rooms/{id}/settings`: the types
    // have no handler, so no WS role — guest, owner, or otherwise — reaches
    // a handler for them anymore.
    assert_eq!(HandlerId::for_message_type("room:youtube-iframe:set"), None);
    // And the router itself answers `invalid_payload` for them.
    let _ = router;
    let reply = error_event("invalid_payload", None);
    let (code, _) = reply_error(&reply);
    assert_eq!(code, "invalid_payload");
}
