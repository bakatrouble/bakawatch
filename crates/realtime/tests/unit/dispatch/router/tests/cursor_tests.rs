//! `cursor:point` routing: guests route to the handler (not role-gated), and
//! the WS bucket answers `rate_limited` once the burst is spent.

use super::basic_tests::rate_kind;
use super::*;
use bakawatch_ratelimit::room::CURSOR_POINT_CELLS;
use bakawatch_ratelimit::room::RoomUser;
use bakawatch_schema::room::Role;
use bakawatch_schema::shared::SessionKind;

#[test]
fn cursor_point_routes_for_guests_then_bucket_denies() {
    // `cursor:point` is not role-gated: a guest in a room session routes to
    // the handler while the bucket allows, and the bucket then answers
    // `rate_limited`.
    let router = frozen_router();
    assert_eq!(
        HandlerId::for_message_type("cursor:point"),
        Some(HandlerId::CursorPoint)
    );
    let key = RoomUser::new("room-a", "guest-1");
    for _ in 0..CURSOR_POINT_CELLS {
        assert!(matches!(
            router.route(
                "cursor:point",
                rate_kind("cursor:point"),
                Some(&key),
                SessionKind::Room,
                Role::Guest,
            ),
            RouteOutcome::CursorPoint
        ));
    }
    let RouteOutcome::Reply(denied) = router.route(
        "cursor:point",
        rate_kind("cursor:point"),
        Some(&key),
        SessionKind::Room,
        Role::Guest,
    ) else {
        panic!("exhausted bucket must reply");
    };
    let (code, _) = reply_error(&denied[0]);
    assert_eq!(code, RATE_LIMITED_CODE);
}
