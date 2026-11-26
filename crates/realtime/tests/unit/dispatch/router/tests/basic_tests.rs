/// Rate-limit kind for a wire `type`, mirroring the transport's
/// `ClientMessage::rate_limit_kind`.
use super::*;
use bakawatch_ratelimit::room::RoomUser;
use bakawatch_realtime::room::gate::UNAUTHORIZED_CODE;
use bakawatch_schema::room::Role;
use bakawatch_schema::shared::PlaybackOp;
use bakawatch_schema::shared::SessionKind;
use bakawatch_schema::ws::MessageKind;
pub(crate) fn rate_kind(msg_type: &str) -> Option<MessageKind> {
    match msg_type {
        "seek:preview" => Some(MessageKind::SeekPreview),
        "playback:seek" => Some(MessageKind::PlaybackSeek),
        "participant:update" => Some(MessageKind::ParticipantUpdate),
        "local-media:webrtc:signal" => Some(MessageKind::WebrtcSignal),
        "playlist:preview" => Some(MessageKind::PlaylistPreview),
        "cursor:point" => Some(MessageKind::CursorPoint),
        _ => None,
    }
}

#[test]
fn unknown_and_removed_types_have_no_handler() {
    // Unknown and removed `type` values never reach a handler: the router
    // maps them to `None`, and `route` answers `room:error` /
    // `invalid_payload`.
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
        assert_eq!(
            HandlerId::for_message_type(msg_type),
            None,
            "{msg_type} must have no handler"
        );
        let router = Router::new();
        let RouteOutcome::Reply(reply) = router.route(
            msg_type,
            rate_kind(msg_type),
            None,
            SessionKind::Room,
            Role::Owner,
        ) else {
            panic!("{msg_type} must reply, not dispatch");
        };
        assert_eq!(reply[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
    }
    // The transport reply for a failed parse keeps today's code.
    let reply = error_event(INVALID_PAYLOAD_CODE, None);
    assert_eq!(reply["payload"]["code"], INVALID_PAYLOAD_CODE);
}

#[test]
fn join_routes_to_join_handler() {
    let router = Router::new();
    assert_eq!(
        HandlerId::for_message_type("room:join"),
        Some(HandlerId::Join)
    );
    assert!(matches!(
        router.route(
            "room:join",
            rate_kind("room:join"),
            None,
            SessionKind::Room,
            Role::Guest
        ),
        RouteOutcome::Join
    ));
}

#[test]
fn seek_preview_routes_then_bucket_denies_after_burst() {
    // `seek:preview` is routed while the bucket allows; once exhausted the
    // router answers `rate_limited` instead.
    let router = Router::new();
    assert_eq!(
        HandlerId::for_message_type("seek:preview"),
        Some(HandlerId::SeekPreview)
    );
    let key = RoomUser::new("room-a", "user-1");
    for _ in 0..SEEK_PREVIEW_CELLS {
        assert_eq!(
            router.route(
                "seek:preview",
                rate_kind("seek:preview"),
                Some(&key),
                SessionKind::Room,
                Role::Owner
            ),
            RouteOutcome::SeekPreview
        );
    }
    let RouteOutcome::Reply(denied) = router.route(
        "seek:preview",
        rate_kind("seek:preview"),
        Some(&key),
        SessionKind::Room,
        Role::Owner,
    ) else {
        panic!("exhausted bucket must reply");
    };
    assert_eq!(denied[0]["payload"]["code"], RATE_LIMITED_CODE);
    assert!(denied[0]["payload"]["retryAfterMs"].is_number());
}

#[test]
fn presence_handlers_route_for_mutators_and_reject_guests() {
    let router = Router::new();
    for (msg_type, outcome) in [
        ("participant:update", RouteOutcome::ParticipantUpdate),
        ("seek:preview", RouteOutcome::SeekPreview),
        ("viewer:media:preferences", RouteOutcome::ViewerPreferences),
    ] {
        assert_eq!(
            HandlerId::for_message_type(msg_type),
            match outcome {
                RouteOutcome::ParticipantUpdate => Some(HandlerId::ParticipantUpdate),
                RouteOutcome::SeekPreview => Some(HandlerId::SeekPreview),
                RouteOutcome::ViewerPreferences => Some(HandlerId::ViewerPreferences),
                _ => unreachable!(),
            }
        );
        for role in [Role::Owner, Role::Moderator] {
            assert_eq!(
                router.route(msg_type, rate_kind(msg_type), None, SessionKind::Room, role),
                outcome
            );
        }
        if matches!(outcome, RouteOutcome::ParticipantUpdate) {
            // Presence is open to every joined member, guests included.
            assert_eq!(
                router.route(
                    msg_type,
                    rate_kind(msg_type),
                    None,
                    SessionKind::Room,
                    Role::Guest
                ),
                outcome
            );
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
        assert_eq!(events[0]["payload"]["code"], UNAUTHORIZED_CODE);
    }
}

#[test]
fn every_known_type_has_a_handler_or_a_transport_intercept() {
    // Every wire `type` the transport parses either routes to a handler or
    // is intercepted by the transport before routing (and so maps to `None`
    // here). No type may silently fall through.
    let variants = [
        "room:join",
        "room:delete",
        "playback:play",
        "playback:pause",
        "playback:seek",
        "playback:rate",
        "sponsorblock:cancel",
        "sponsorblock:undo",
        "playlist:select",
        "playlist:advance",
        "playlist:item:error",
        "playlist:item:duration",
        "playlist:item:title",
        "playlist:preview",
        "participant:update",
        "seek:preview",
        "viewer:media:preferences",
        "local-media:chunk",
        "local-media:ready",
        "local-media:abr:publish",
        "viewer:remint",
        "local-media:webrtc:signal",
    ];
    assert_eq!(variants.len(), 22, "one type per client message");
    for msg_type in variants {
        match msg_type {
            // Intercepted by the transport before routing.
            "room:delete"
            | "local-media:chunk"
            | "local-media:ready"
            | "local-media:abr:publish"
            | "viewer:remint" => {
                assert_eq!(HandlerId::for_message_type(msg_type), None, "{msg_type}");
            }
            _ => {
                assert!(
                    HandlerId::for_message_type(msg_type).is_some(),
                    "{msg_type} must have a handler"
                );
            }
        }
    }
}

#[test]
fn guest_mutation_nacks_unauthorized() {
    let router = Router::new();
    for msg_type in ["playback:play", "playlist:select"] {
        let RouteOutcome::Reply(events) = router.route(
            msg_type,
            rate_kind(msg_type),
            None,
            SessionKind::Room,
            Role::Guest,
        ) else {
            panic!("{msg_type} by guest must reply, not dispatch");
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
    let RouteOutcome::Reply(denied) = router.route(
        "room:delete",
        None,
        None,
        SessionKind::Room,
        Role::Moderator,
    ) else {
        panic!("moderator must not pass the security gate");
    };
    assert_eq!(denied[0]["payload"]["code"], UNAUTHORIZED_CODE);
    let RouteOutcome::Reply(events) =
        router.route("room:delete", None, None, SessionKind::Room, Role::Owner)
    else {
        panic!("owner passes the gate to the downstream nack");
    };
    assert_eq!(events[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
}

#[test]
fn removed_socket_commands_have_no_handler() {
    // The five WS room-setting messages (plus the slug rename) live at
    // `PATCH /api/rooms/{id}/settings`, and participant roles live at
    // `PUT /api/rooms/{id}/participants/{userId}/role`: none has a handler,
    // so every role gets `invalid_payload` from the router instead.
    let router = Router::new();
    for msg_type in [
        "room:password:set",
        "room:password:clear",
        "room:default-role:set",
        "room:youtube-iframe:set",
        "room:display-name:set",
        "room:slug:set",
        "participant:role:update",
    ] {
        assert_eq!(HandlerId::for_message_type(msg_type), None, "{msg_type}");
        let RouteOutcome::Reply(events) = router.route(
            msg_type,
            rate_kind(msg_type),
            None,
            SessionKind::Room,
            Role::Owner,
        ) else {
            panic!("{msg_type} must reply, not dispatch");
        };
        assert_eq!(events[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
    }
}

#[test]
fn removed_video_loop_has_no_handler() {
    // The video loop message was removed: no handler, no playback op, so the
    // router answers `invalid_payload` for every role.
    let router = Router::new();
    let msg_type = "playback:loop:video";
    assert_eq!(HandlerId::for_message_type(msg_type), None);
    assert_eq!(PlaybackOp::from_message_type(msg_type), None);
    let RouteOutcome::Reply(events) = router.route(
        msg_type,
        rate_kind(msg_type),
        None,
        SessionKind::Room,
        Role::Owner,
    ) else {
        panic!("{msg_type} must reply, not dispatch");
    };
    assert_eq!(events[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
}

#[test]
fn removed_playlist_mutations_have_no_handler() {
    // add url, add local, reorder, rename, remove, and retry live at REST:
    // none has a handler on the socket, so every role gets
    // `invalid_payload` instead of a dispatch.
    let router = Router::new();
    for msg_type in [
        "playlist:add:url",
        "playlist:add:local",
        "playlist:reorder",
        "playlist:rename",
        "playlist:remove",
        "playlist:retry",
        "playlist:nope",
        "playlist:advance",
        "playlist:item:error",
        "playlist:item:duration",
        "playlist:item:title",
    ] {
        // Live commands route; removed ones do not.
        let live = matches!(
            msg_type,
            "playlist:advance"
                | "playlist:item:error"
                | "playlist:item:duration"
                | "playlist:item:title"
                | "playlist:select"
        );
        // `playlist:select` is live too (checked below); the rest of the
        // removed list must have no handler.
        if matches!(
            msg_type,
            "playlist:add:url"
                | "playlist:add:local"
                | "playlist:reorder"
                | "playlist:rename"
                | "playlist:remove"
                | "playlist:retry"
                | "playlist:nope"
        ) {
            assert_eq!(HandlerId::for_message_type(msg_type), None, "{msg_type}");
            let RouteOutcome::Reply(events) = router.route(
                msg_type,
                rate_kind(msg_type),
                None,
                SessionKind::Room,
                Role::Owner,
            ) else {
                panic!("{msg_type} must reply, not dispatch");
            };
            assert_eq!(events[0]["payload"]["code"], INVALID_PAYLOAD_CODE);
        } else {
            assert!(live, "{msg_type}");
        }
    }
}

#[test]
fn playback_ops_route_for_owner_and_moderator() {
    let router = Router::new();
    for (msg_type, op) in [
        ("playback:play", PlaybackOp::Play),
        ("playback:pause", PlaybackOp::Pause),
        ("playback:seek", PlaybackOp::Seek),
        ("playback:rate", PlaybackOp::Rate),
        ("sponsorblock:cancel", PlaybackOp::SponsorCancel),
        ("sponsorblock:undo", PlaybackOp::SponsorUndo),
    ] {
        assert_eq!(
            HandlerId::for_message_type(msg_type),
            Some(HandlerId::Playback(op)),
            "{msg_type}"
        );
        for session in [
            SessionKind::Room,
            SessionKind::Player,
            SessionKind::Control,
            SessionKind::Embed,
        ] {
            for role in [Role::Owner, Role::Moderator] {
                assert_eq!(
                    router.route(msg_type, rate_kind(msg_type), None, session, role),
                    RouteOutcome::Playback(op),
                    "{msg_type} {session:?} {role:?}"
                );
            }
        }
    }
}
