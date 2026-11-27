use bakawatch_ratelimit::room::{RoomLimits, SEEK_PREVIEW_CELLS};
use bakawatch_realtime::dispatch::router::*;
use bakawatch_schema::ws::ServerMessage;
use governor::clock::FakeRelativeClock;

/// A router whose WS buckets run on a fake clock. A burst test drains a
/// bucket with a loop; on the wall clock, a slow run would refill it
/// mid-loop and the denial would never come.
pub(crate) fn frozen_router() -> Router<FakeRelativeClock> {
    Router::with_limits(RoomLimits::with_clock(&FakeRelativeClock::default()))
}

/// The code and retry of a `room:error` reply; panics on any other message,
/// so a wrong reply shape fails the test.
pub(crate) fn reply_error(event: &ServerMessage) -> (&str, Option<u64>) {
    match event {
        ServerMessage::RoomError(error) => (&error.payload.code, error.payload.retry_after_ms),
        other => panic!("expected room:error, got {other:?}"),
    }
}

mod basic_tests;
mod cursor_tests;
mod rate_tests;
