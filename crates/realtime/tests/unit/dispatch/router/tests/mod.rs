use bakawatch_ratelimit::room::{RoomLimits, SEEK_PREVIEW_CELLS};
use bakawatch_realtime::dispatch::router::*;
use governor::clock::FakeRelativeClock;

/// A router whose WS buckets run on a fake clock. A burst test drains a
/// bucket with a loop; on the wall clock, a slow run would refill it
/// mid-loop and the denial would never come.
pub(crate) fn frozen_router() -> Router<FakeRelativeClock> {
    Router::with_limits(RoomLimits::with_clock(&FakeRelativeClock::default()))
}

mod basic_tests;
mod cursor_tests;
mod rate_tests;
