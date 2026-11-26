//! WS rate limiting: the per-`(room, user)` GCRA
//! buckets the dispatch router checks.
//!
//! One [`governor`] keyed limiter per message kind, keyed by [`RoomUser`].
//! The generic governor/HTTP machinery (extractors, layers, metrics) lives
//! in the sibling [`crate::http`], [`crate::keys`] and [`crate::metrics`]
//! modules.

use bakawatch_schema::ws::MessageKind;
use std::num::NonZeroU32;
use std::time::Duration;

use governor::{Quota, RateLimiter, middleware::NoOpMiddleware, state::keyed::DashMapStateStore};

/// The clock trait [`RoomLimits`] is generic over, and the production clock
/// ([`QuantaClock`]). Re-exported so callers that inject a clock need no
/// `governor` dependency of their own.
pub use governor::clock::{Clock, FakeRelativeClock, QuantaClock};

/// Key for the per-`(room, user)` WS buckets.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RoomUser {
    /// Room id (slug).
    pub room: String,
    /// User id (or anonymous identity id).
    pub user: String,
}

impl RoomUser {
    /// Build a key from a room id and a user id.
    pub fn new(room: impl Into<String>, user: impl Into<String>) -> Self {
        Self {
            room: room.into(),
            user: user.into(),
        }
    }
}

/// `seek:preview`: 480 cells per 24 s (10x).
pub const SEEK_PREVIEW_CELLS: u32 = 480;
/// `seek:preview` replenishment period: 24 s / 48.
pub const SEEK_PREVIEW_PERIOD: Duration = Duration::from_millis(50);
/// `playback:seek`: 600 cells, one per 10 ms (sustained 100 per second, 10x).
/// A scrub sends throttled in-progress seeks (one per 250 ms, ~4/s) plus one
/// final seek on release, so a continuous 10 s scrub is ~41 messages: inside
/// the 60-cell burst, and the 10/s refill outruns the client's ~4/s drain.
/// Keep in step with the client's SEEK_PROGRESS_THROTTLE_MS in
/// web/src/components/player/RoomPlayer.vue.
pub const PLAYBACK_SEEK_CELLS: u32 = 600;
/// `playback:seek` replenishment period: 1 cell per 10 ms (sustained 100/s).
pub const PLAYBACK_SEEK_PERIOD: Duration = Duration::from_millis(10);
const PLAYBACK_TOGGLE_CELLS_NZ: NonZeroU32 = nonzero(PLAYBACK_TOGGLE_CELLS);
/// `playback:play` / `playback:pause` share one bucket: 20 cells, one per
/// 250 ms (sustained 4 per second). A double click or key repeat is a handful
/// of commands; a burst beyond that is dropped before it reaches the room.
pub const PLAYBACK_TOGGLE_CELLS: u32 = 20;
/// `playback:play`/`playback:pause` replenishment period: 250 ms (4/s).
pub const PLAYBACK_TOGGLE_PERIOD: Duration = Duration::from_millis(250);
/// `participant:update`: 30 cells per 15 s.
pub const PARTICIPANT_UPDATE_CELLS: u32 = 30;
/// `participant:update` replenishment period: 15 s / 30.
pub const PARTICIPANT_UPDATE_PERIOD: Duration = Duration::from_millis(500);
/// `cursor:point`: 60 cells, one per 50 ms (sustained 20 per second).
pub const CURSOR_POINT_CELLS: u32 = 60;
/// `cursor:point` replenishment period: 50 ms (20 per second).
pub const CURSOR_POINT_PERIOD: Duration = Duration::from_millis(50);
/// `webrtc:signal`: 60 cells per 20 s.
pub const WEBRTC_SIGNAL_CELLS: u32 = 60;
/// `webrtc:signal` replenishment period: 20 s / 60.
pub const WEBRTC_SIGNAL_PERIOD: Duration = Duration::from_millis(20_000 / 60);
/// `playlist:preview`: 30 cells per minute per `(room, user)`.
pub const PLAYLIST_PREVIEW_CELLS: u32 = 30;
/// `playlist:preview` replenishment period: 60 s / 30.
pub const PLAYLIST_PREVIEW_PERIOD: Duration = Duration::from_secs(2);
/// `room:join` attempt against a named room: 10 burst, one per 6 s (10 per
/// minute sustained), per `(room, user)`. Every attempt that reaches the
/// password gate spends a cell, so a wrong-password run hits the limit.
pub const ROOM_JOIN_CELLS: u32 = 10;
/// `room:join` replenishment period: 6 s (10 per minute).
pub const ROOM_JOIN_PERIOD: Duration = Duration::from_secs(6);
/// Cells consumed per `webrtc:signal` message: clients batch up to 4 signals
/// per message, so one message costs 4 cells.
pub const WEBRTC_SIGNAL_BATCH: u32 = 4;

/// The `*_CELLS` quotas as [`NonZeroU32`] constants, evaluated at compile
/// time so a zero literal fails the build instead of panicking at runtime.
const SEEK_PREVIEW_CELLS_NZ: NonZeroU32 = nonzero(SEEK_PREVIEW_CELLS);
const CURSOR_POINT_CELLS_NZ: NonZeroU32 = nonzero(CURSOR_POINT_CELLS);
/// The `*_CELLS` quotas as [`NonZeroU32`] constants, evaluated at compile
/// time so a zero literal fails the build instead of panicking at runtime.
const PLAYBACK_SEEK_CELLS_NZ: NonZeroU32 = nonzero(PLAYBACK_SEEK_CELLS);
/// The `*_CELLS` quotas as [`NonZeroU32`] constants, evaluated at compile
/// time so a zero literal fails the build instead of panicking at runtime.
const PARTICIPANT_UPDATE_CELLS_NZ: NonZeroU32 = nonzero(PARTICIPANT_UPDATE_CELLS);
/// The `*_CELLS` quotas as [`NonZeroU32`] constants, evaluated at compile
/// time so a zero literal fails the build instead of panicking at runtime.
const WEBRTC_SIGNAL_CELLS_NZ: NonZeroU32 = nonzero(WEBRTC_SIGNAL_CELLS);
/// The `*_CELLS` quotas as [`NonZeroU32`] constants, evaluated at compile
/// time so a zero literal fails the build instead of panicking at runtime.
const PLAYLIST_PREVIEW_CELLS_NZ: NonZeroU32 = nonzero(PLAYLIST_PREVIEW_CELLS);
const ROOM_JOIN_CELLS_NZ: NonZeroU32 = nonzero(ROOM_JOIN_CELLS);
/// [`WEBRTC_SIGNAL_BATCH`] as a [`NonZeroU32`], evaluated at compile time.
const WEBRTC_SIGNAL_BATCH_NZ: NonZeroU32 = nonzero(WEBRTC_SIGNAL_BATCH);

use crate::nonzero;

/// One keyed bucket set, timed by clock `C`. Production uses [`QuantaClock`]
/// (the `RoomLimits` default); tests inject a fake clock through
/// [`RoomLimits::with_clock`] so a burst cannot refill mid-run.
type RoomLimiter<C> =
    RateLimiter<RoomUser, DashMapStateStore<RoomUser>, C, NoOpMiddleware<<C as Clock>::Instant>>;

fn quota(cells: NonZeroU32, period: Duration) -> Quota {
    let Some(quota) = Quota::with_period(period) else {
        // `period` is always one of the nonzero `*_PERIOD` consts;
        // `with_period` fails only on a zero period, so this arm is dead by
        // construction. Loud startup failure (fail-closed) instead of a panic.
        tracing::error!("ws rate-limit quota failed for nonzero period; refusing to run unlimited");
        std::process::exit(1);
    };
    quota.allow_burst(cells)
}

/// Outcome of [`RoomLimits::check`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Check {
    /// Whether the message may be processed.
    pub allowed: bool,
    /// Time until the next cell is available; zero when allowed.
    pub retry_after: Duration,
}

impl Check {
    fn allowed() -> Self {
        Self {
            allowed: true,
            retry_after: Duration::ZERO,
        }
    }

    fn denied(retry_after: Duration) -> Self {
        Self {
            allowed: false,
            retry_after,
        }
    }
}

/// The eight per-`(room, user)` WS buckets, timed by clock `C`. The dispatch
/// `Router` owns one instance, so the type has no `Clone`.
#[derive(Debug)]
pub struct RoomLimits<C: Clock = QuantaClock> {
    seek_preview: RoomLimiter<C>,
    playback_seek: RoomLimiter<C>,
    playback_toggle: RoomLimiter<C>,
    participant_update: RoomLimiter<C>,
    cursor_point: RoomLimiter<C>,
    webrtc_signal: RoomLimiter<C>,
    playlist_preview: RoomLimiter<C>,
    room_join: RoomLimiter<C>,
}

impl RoomLimits<QuantaClock> {
    /// Build all eight buckets with the quotas above, timed by the wall clock.
    #[must_use]
    pub fn new() -> Self {
        Self::with_clock(&QuantaClock::default())
    }
}

impl<C: Clock + Clone> RoomLimits<C> {
    /// Build all eight buckets with the quotas above, timed by `clock`. Every
    /// bucket reads the same clock; a fake clock makes refill deterministic.
    #[must_use]
    pub fn with_clock(clock: &C) -> Self {
        let bucket = |cells: NonZeroU32, period: Duration| {
            RoomLimiter::dashmap_with_clock(quota(cells, period), clock.clone())
        };
        Self {
            seek_preview: bucket(SEEK_PREVIEW_CELLS_NZ, SEEK_PREVIEW_PERIOD),
            playback_seek: bucket(PLAYBACK_SEEK_CELLS_NZ, PLAYBACK_SEEK_PERIOD),
            playback_toggle: bucket(PLAYBACK_TOGGLE_CELLS_NZ, PLAYBACK_TOGGLE_PERIOD),
            participant_update: bucket(PARTICIPANT_UPDATE_CELLS_NZ, PARTICIPANT_UPDATE_PERIOD),
            cursor_point: bucket(CURSOR_POINT_CELLS_NZ, CURSOR_POINT_PERIOD),
            webrtc_signal: bucket(WEBRTC_SIGNAL_CELLS_NZ, WEBRTC_SIGNAL_PERIOD),
            playlist_preview: bucket(PLAYLIST_PREVIEW_CELLS_NZ, PLAYLIST_PREVIEW_PERIOD),
            room_join: bucket(ROOM_JOIN_CELLS_NZ, ROOM_JOIN_PERIOD),
        }
    }
}

impl<C: Clock> RoomLimits<C> {
    /// GCRA check for one message. `webrtc:signal` consumes
    /// [`WEBRTC_SIGNAL_BATCH`] cells per message; the rest consume one.
    /// A batch that can never fit (config bug) denies (fail-closed).
    #[must_use]
    pub fn check(&self, kind: MessageKind, key: &RoomUser) -> Check {
        // Every arm carries a nonzero cell count by construction
        // (`NonZeroU32::MIN` is 1; the batch const is compile-time checked),
        // so no `Option` handling is needed to build the `NonZeroU32`.
        let (limiter, cells) = match kind {
            MessageKind::SeekPreview => (&self.seek_preview, NonZeroU32::MIN),
            MessageKind::PlaybackSeek => (&self.playback_seek, NonZeroU32::MIN),
            MessageKind::PlaybackToggle => (&self.playback_toggle, NonZeroU32::MIN),
            MessageKind::ParticipantUpdate => (&self.participant_update, NonZeroU32::MIN),
            MessageKind::CursorPoint => (&self.cursor_point, NonZeroU32::MIN),
            MessageKind::WebrtcSignal => (&self.webrtc_signal, WEBRTC_SIGNAL_BATCH_NZ),
            MessageKind::PlaylistPreview => (&self.playlist_preview, NonZeroU32::MIN),
            MessageKind::RoomJoin => (&self.room_join, NonZeroU32::MIN),
        };
        match limiter.check_key_n(key, cells) {
            Ok(Ok(())) => Check::allowed(),
            Ok(Err(not_until)) => Check::denied(not_until.wait_time_from(limiter.clock().now())),
            Err(_) => Check::denied(Duration::ZERO),
        }
    }
}

impl Default for RoomLimits<QuantaClock> {
    fn default() -> Self {
        Self::new()
    }
}
