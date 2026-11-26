# WS rate limiting: per-`(room, user)` buckets

Module: `crates/ratelimit/src/room.rs`.

Dependencies: `bakawatch_schema::ws::MessageKind`, `std::{num::NonZeroU32,
time::Duration}`, `governor` (`Quota`, `RateLimiter`, `QuantaClock`,
`DashMapStateStore`), `crate::nonzero`.

One `governor` keyed limiter per message kind, keyed by `RoomUser`, checked by
the realtime dispatch router before a handler runs. In-process by design: a
single node holds no Valkey pub/sub, and the buckets have no I/O to fail.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `RoomUser` | `#[derive(Clone, Debug, PartialEq, Eq, Hash)] pub struct` | `room: String`, `user: String` (account uid or anonymous identity id). | — |
| `RoomUser::new` | `pub fn new(room: impl Into<String>, user: impl Into<String>) -> Self` | Constructor. | None. |
| `SEEK_PREVIEW_CELLS` | `pub const u32 = 480` | `seek:preview` cells (10x headroom). | — |
| `SEEK_PREVIEW_PERIOD` | `pub const Duration = 50ms` | Refill period; 480 × 50 ms = 24 s. | — |
| `PLAYBACK_SEEK_CELLS` | `pub const u32 = 600` | `playback:seek` cells. | — |
| `PLAYBACK_SEEK_PERIOD` | `pub const Duration = 10ms` | 1 cell per 10 ms (100/s sustained). A throttled scrub sends ~4/s plus one final seek. | — |
| `PLAYBACK_TOGGLE_CELLS` | `pub const u32 = 20` | Shared `playback:play`/`playback:pause` cells. | — |
| `PLAYBACK_TOGGLE_PERIOD` | `pub const Duration = 250ms` | 4/s sustained. | — |
| `PARTICIPANT_UPDATE_CELLS` | `pub const u32 = 30` | `participant:update` cells. | — |
| `PARTICIPANT_UPDATE_PERIOD` | `pub const Duration = 500ms` | 2/s sustained. | — |
| `CURSOR_POINT_CELLS` | `pub const u32 = 60` | `cursor:point` cells. | — |
| `CURSOR_POINT_PERIOD` | `pub const Duration = 50ms` | 20/s sustained. | — |
| `WEBRTC_SIGNAL_CELLS` | `pub const u32 = 60` | `webrtc:signal` cells. | — |
| `WEBRTC_SIGNAL_PERIOD` | `pub const Duration = 333ms` | `20_000 / 60` ms. | — |
| `PLAYLIST_PREVIEW_CELLS` | `pub const u32 = 30` | `playlist:preview` cells per minute. | — |
| `PLAYLIST_PREVIEW_PERIOD` | `pub const Duration = 2s` | 60 s / 30. | — |
| `WEBRTC_SIGNAL_BATCH` | `pub const u32 = 4` | Cells one `webrtc:signal` message costs (clients batch up to 4 signals). | — |
| `*_CELLS_NZ` | private `const NonZeroU32` | Compile-time `nonzero` forms of the quotas, so a zero literal fails the build. | — |
| `RoomLimiter` | `type = RateLimiter<RoomUser, DashMapStateStore<RoomUser>, QuantaClock>` (private) | Keyed GCRA limiter type. | — |
| `quota` | `fn quota(cells: NonZeroU32, period: Duration) -> Quota` (private) | `Quota::with_period(period).allow_burst(cells)`. The `None` arm is dead by construction; it logs and exits the process instead of running unlimited. | May exit the process. |
| `Check` | `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct` | `allowed: bool`, `retry_after: Duration` (zero when allowed). | — |
| `Check::allowed` | `fn allowed() -> Self` (private) | Allowed, zero wait. | None. |
| `Check::denied` | `fn denied(retry_after: Duration) -> Self` (private) | Denied with a wait. | None. |
| `RoomLimits` | `#[derive(Debug)] pub struct` | Eight limiters: `seek_preview`, `playback_seek`, `playback_toggle`, `participant_update`, `cursor_point`, `webrtc_signal`, `playlist_preview`, `room_join`. Clone is not implemented; the hub holds one instance (the doc comment says "Clone shares the buckets", but no `Clone` impl exists). | — |
| `RoomLimits::new` | `pub fn new() -> Self` | Builds all eight with the quotas above. | Allocates eight maps. |
| `RoomLimits::check` | `pub fn check(&self, kind: MessageKind, key: &RoomUser) -> Check` | Selects the limiter and the cell cost (`WEBRTC_SIGNAL_BATCH` for `WebrtcSignal`, one cell otherwise), calls `check_key_n`; `Ok(Err(not_until))` → denied with `wait_time_from(clock.now())`; `Err` (batch can never fit) → denied with zero wait (fail closed). | Mutates limiter state (consumes cells). |
| `RoomLimits::retain_recent` | `pub fn retain_recent(&self)` | Drops keys indistinguishable from fresh, on all eight. | Mutates the key maps. |
| `RoomLimits::key_count` | `pub fn key_count(&self) -> usize` | Sum of live keys across the eight buckets (estimate; used by tests/metrics; the health body does not read it). | None. |
| `impl Default for RoomLimits` | `fn default() -> Self` | `RoomLimits::new()`. | None. |

Mapping to message kinds (`MessageKind` from `bakawatch-schema::ws`):
`SeekPreview`, `PlaybackSeek`, `PlaybackToggle`, `ParticipantUpdate`,
`CursorPoint`, `WebrtcSignal`, `PlaylistPreview`, `RoomJoin`. `RoomJoin` is
not checked by `Router::route`: the join flow spends it before any password
verify and answers `room:join:rejected` `rate_limited`
(`crates/realtime/src/dispatch/store_join.rs`). Buckets without a `MessageKind`
(room settings, playlist mutations, presence media) have no WS bucket; they
rely on the router gate.
