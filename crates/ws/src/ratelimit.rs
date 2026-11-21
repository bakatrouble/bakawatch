//! WS-only rate limiting (SYNC-207 step 6): the per-`(room, user)` GCRA
//! buckets the dispatch router checks (PLAN §2.7).
//!
//! Moved from `bakasync::ratelimit::{keys::RoomUser, ws}` with no behaviour
//! change: one [`governor`] keyed limiter per message kind, keyed by
//! [`RoomUser`]. The monolith re-exports this module from its original
//! `crate::ratelimit::ws` path (and `RoomUser` from `crate::ratelimit::keys`)
//! so existing paths keep working. The generic governor/HTTP machinery
//! (extractors, layers, metrics) stays in the monolith.

use std::num::NonZeroU32;
use std::time::Duration;

use governor::{
    Quota, RateLimiter,
    clock::{Clock as _, QuantaClock},
    state::keyed::DashMapStateStore,
};

/// Key for the per-`(room, user)` WS buckets (PLAN §2.7).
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

/// `seek:preview`: 480 cells per 24 s (10x) (PLAN §2.7).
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
/// `participant:update`: 30 cells per 15 s (PLAN §2.7).
pub const PARTICIPANT_UPDATE_CELLS: u32 = 30;
/// `participant:update` replenishment period: 15 s / 30.
pub const PARTICIPANT_UPDATE_PERIOD: Duration = Duration::from_millis(500);
/// `webrtc:signal`: 60 cells per 20 s (PLAN §2.7).
pub const WEBRTC_SIGNAL_CELLS: u32 = 60;
/// `webrtc:signal` replenishment period: 20 s / 60.
pub const WEBRTC_SIGNAL_PERIOD: Duration = Duration::from_millis(20_000 / 60);
/// `playlist:preview`: 30 cells per minute per `(room, user)` (PLAN §2.7).
pub const PLAYLIST_PREVIEW_CELLS: u32 = 30;
/// `playlist:preview` replenishment period: 60 s / 30.
pub const PLAYLIST_PREVIEW_PERIOD: Duration = Duration::from_secs(2);
/// Cells consumed per `webrtc:signal` message: clients batch up to 4 signals
/// per message, so one message costs 4 cells.
pub const WEBRTC_SIGNAL_BATCH: u32 = 4;

/// The `*_CELLS` quotas as [`NonZeroU32`] constants, evaluated at compile
/// time so a zero literal fails the build instead of panicking at runtime.
const SEEK_PREVIEW_CELLS_NZ: NonZeroU32 = nonzero(SEEK_PREVIEW_CELLS);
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
/// [`WEBRTC_SIGNAL_BATCH`] as a [`NonZeroU32`], evaluated at compile time.
const WEBRTC_SIGNAL_BATCH_NZ: NonZeroU32 = nonzero(WEBRTC_SIGNAL_BATCH);

/// Compile-time `u32` → [`NonZeroU32`] (mirrors the monolith helper: a zero
/// quota literal fails the build instead of panicking at runtime).
const fn nonzero(value: u32) -> NonZeroU32 {
    match NonZeroU32::new(value) {
        Some(nz) => nz,
        None => panic!("ws rate-limit quota must be nonzero"),
    }
}

type RoomLimiter = RateLimiter<RoomUser, DashMapStateStore<RoomUser>, QuantaClock>;

fn quota(cells: NonZeroU32, period: Duration) -> Quota {
    match Quota::with_period(period) {
        Some(quota) => quota.allow_burst(cells),
        // `period` is always one of the nonzero `*_PERIOD` consts;
        // `with_period` fails only on a zero period, so this arm is dead by
        // construction. Loud startup failure (fail-closed) instead of a panic.
        None => {
            tracing::error!(
                "ws rate-limit quota failed for nonzero period; refusing to run unlimited"
            );
            std::process::exit(1);
        }
    }
}

/// WS message kinds with a per-`(room, user)` bucket (PLAN §2.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WsMessageKind {
    /// `seek:preview`: 480 per 24 s.
    SeekPreview,
    /// `playback:seek`: 60 per 6 s (10 per second sustained).
    PlaybackSeek,
    /// `participant:update`: 30 per 15 s.
    ParticipantUpdate,
    /// `webrtc:signal`: 60 cells per 20 s, 4 cells per message.
    WebrtcSignal,
    /// `playlist:preview`: 30 per minute (T23).
    PlaylistPreview,
}

/// Outcome of [`WsRateLimits::check`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WsCheck {
    /// Whether the message may be processed.
    pub allowed: bool,
    /// Time until the next cell is available; zero when allowed.
    pub retry_after: Duration,
}

impl WsCheck {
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

/// The four per-`(room, user)` WS buckets. Clone shares the buckets.
#[derive(Debug)]
pub struct WsRateLimits {
    seek_preview: RoomLimiter,
    playback_seek: RoomLimiter,
    participant_update: RoomLimiter,
    webrtc_signal: RoomLimiter,
    playlist_preview: RoomLimiter,
}

impl WsRateLimits {
    /// Build all four buckets with the PLAN §2.7 quotas.
    pub fn new() -> Self {
        Self {
            seek_preview: RoomLimiter::dashmap(quota(SEEK_PREVIEW_CELLS_NZ, SEEK_PREVIEW_PERIOD)),
            playback_seek: RoomLimiter::dashmap(quota(
                PLAYBACK_SEEK_CELLS_NZ,
                PLAYBACK_SEEK_PERIOD,
            )),
            participant_update: RoomLimiter::dashmap(quota(
                PARTICIPANT_UPDATE_CELLS_NZ,
                PARTICIPANT_UPDATE_PERIOD,
            )),
            webrtc_signal: RoomLimiter::dashmap(quota(
                WEBRTC_SIGNAL_CELLS_NZ,
                WEBRTC_SIGNAL_PERIOD,
            )),
            playlist_preview: RoomLimiter::dashmap(quota(
                PLAYLIST_PREVIEW_CELLS_NZ,
                PLAYLIST_PREVIEW_PERIOD,
            )),
        }
    }

    /// GCRA check for one message. `webrtc:signal` consumes
    /// [`WEBRTC_SIGNAL_BATCH`] cells per message; the rest consume one.
    /// A batch that can never fit (config bug) denies (fail-closed).
    pub fn check(&self, kind: WsMessageKind, key: &RoomUser) -> WsCheck {
        // Every arm carries a nonzero cell count by construction
        // (`NonZeroU32::MIN` is 1; the batch const is compile-time checked),
        // so no `Option` handling is needed to build the `NonZeroU32`.
        let (limiter, cells) = match kind {
            WsMessageKind::SeekPreview => (&self.seek_preview, NonZeroU32::MIN),
            WsMessageKind::PlaybackSeek => (&self.playback_seek, NonZeroU32::MIN),
            WsMessageKind::ParticipantUpdate => (&self.participant_update, NonZeroU32::MIN),
            WsMessageKind::WebrtcSignal => (&self.webrtc_signal, WEBRTC_SIGNAL_BATCH_NZ),
            WsMessageKind::PlaylistPreview => (&self.playlist_preview, NonZeroU32::MIN),
        };
        match limiter.check_key_n(key, cells) {
            Ok(Ok(())) => WsCheck::allowed(),
            Ok(Err(not_until)) => WsCheck::denied(not_until.wait_time_from(limiter.clock().now())),
            Err(_) => WsCheck::denied(Duration::ZERO),
        }
    }

    /// Drop keys whose state is indistinguishable from fresh. Run on a timer.
    pub fn retain_recent(&self) {
        self.seek_preview.retain_recent();
        self.playback_seek.retain_recent();
        self.participant_update.retain_recent();
        self.webrtc_signal.retain_recent();
        self.playlist_preview.retain_recent();
    }

    /// Number of live keys across all four buckets (estimate, for metrics).
    pub fn key_count(&self) -> usize {
        self.seek_preview.len()
            + self.playback_seek.len()
            + self.participant_update.len()
            + self.webrtc_signal.len()
            + self.playlist_preview.len()
    }
}

impl Default for WsRateLimits {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(room: &str, user: &str) -> RoomUser {
        RoomUser::new(room, user)
    }

    #[test]
    fn seek_preview_allows_burst_then_denies() {
        let limits = WsRateLimits::new();
        let k = key("room-a", "user-1");
        for _ in 0..SEEK_PREVIEW_CELLS {
            assert!(limits.check(WsMessageKind::SeekPreview, &k).allowed);
        }
        let denied = limits.check(WsMessageKind::SeekPreview, &k);
        assert!(!denied.allowed);
        assert!(denied.retry_after > Duration::ZERO);
    }

    #[test]
    fn buckets_are_per_room_and_user() {
        let limits = WsRateLimits::new();
        let a = key("room-a", "user-1");
        for _ in 0..SEEK_PREVIEW_CELLS {
            assert!(limits.check(WsMessageKind::SeekPreview, &a).allowed);
        }
        assert!(!limits.check(WsMessageKind::SeekPreview, &a).allowed);
        // Same user, other room: fresh bucket.
        assert!(
            limits
                .check(WsMessageKind::SeekPreview, &key("room-b", "user-1"))
                .allowed
        );
        // Same room, other user: fresh bucket.
        assert!(
            limits
                .check(WsMessageKind::SeekPreview, &key("room-a", "user-2"))
                .allowed
        );
    }

    #[test]
    fn each_kind_enforces_its_own_burst() {
        let limits = WsRateLimits::new();
        let k = key("room-a", "user-1");
        for _ in 0..PLAYBACK_SEEK_CELLS {
            assert!(limits.check(WsMessageKind::PlaybackSeek, &k).allowed);
        }
        assert!(!limits.check(WsMessageKind::PlaybackSeek, &k).allowed);
        for _ in 0..PARTICIPANT_UPDATE_CELLS {
            assert!(limits.check(WsMessageKind::ParticipantUpdate, &k).allowed);
        }
        assert!(!limits.check(WsMessageKind::ParticipantUpdate, &k).allowed);
    }

    #[test]
    fn playlist_preview_allows_thirty_per_minute() {
        use super::{PLAYLIST_PREVIEW_CELLS, WsMessageKind};
        let limits = WsRateLimits::new();
        let k = key("room-a", "user-1");
        for _ in 0..PLAYLIST_PREVIEW_CELLS {
            assert!(limits.check(WsMessageKind::PlaylistPreview, &k).allowed);
        }
        let denied = limits.check(WsMessageKind::PlaylistPreview, &k);
        assert!(!denied.allowed);
        assert!(denied.retry_after > Duration::ZERO);
    }

    #[test]
    fn webrtc_signal_consumes_a_batch_of_four() {
        let limits = WsRateLimits::new();
        let k = key("room-a", "user-1");
        // 60 cells / 4 per message = 15 messages fit.
        for _ in 0..(WEBRTC_SIGNAL_CELLS / WEBRTC_SIGNAL_BATCH) {
            assert!(limits.check(WsMessageKind::WebrtcSignal, &k).allowed);
        }
        assert!(!limits.check(WsMessageKind::WebrtcSignal, &k).allowed);
    }
}
