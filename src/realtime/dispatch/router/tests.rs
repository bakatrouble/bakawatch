use super::*;
use crate::ratelimit::ws::SEEK_PREVIEW_CELLS;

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
    for msg in ["playback:play", "playlist:select", "participant:update"] {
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
    use crate::ws::signal::{SIGNAL_MESSAGE_TYPE, SIGNAL_MESSAGE_TYPE_LEGACY};

    let router = Router::new();
    for name in [SIGNAL_MESSAGE_TYPE, SIGNAL_MESSAGE_TYPE_LEGACY] {
        assert_eq!(router.handler_for(name), Some(HandlerId::Signal));
    }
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
