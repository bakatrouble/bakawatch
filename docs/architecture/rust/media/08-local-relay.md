# Local-file relay (L01) and local HLS (L03)

Files: `crates/media/src/local/mod.rs`, `blocks.rs`, `range.rs`, `viewer.rs`,
`relay.rs`, `serve.rs`, `hls.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `mod.rs` | module inventory, re-exports | the submodules |
| `blocks.rs` | block size and range→block math | none |
| `range.rs` | `Range` parsing, `Content-Range` text | none |
| `viewer.rs` | viewer capability token mint/hash/validate | `base64`, `rand`, `sha2`, `bakawatch_store` (`Store`, `media::{ViewerCapability, ViewerError}`, `valkey::VIEWER_CAPABILITY_TTL_SECS`) |
| `relay.rs` | pending chunk table, provider presence, chunk wire parsing | `base64`, `rand`, `serde_json`, `tokio::sync::oneshot`, `std::collections` |
| `serve.rs` | `RangeService`, the read gate, block assembly, playlist serving | `std::net::IpAddr`, `std::time::Duration`, `bakawatch_schema::shared::FanoutEvent`, `tokio::sync::broadcast`, `hls`, `range`, `relay`, `viewer`, `bakawatch_store::media::LocalMediaMeta` |
| `hls.rs` | ABR publish validation, master/variant playlist text | `bakawatch_schema::shared::{AbrVariant, media::{MAX_BANDWIDTH_BPS, MAX_VARIANT_BYTES}}`, `bakawatch_store::media::{AbrInfo, LocalMediaMeta}`, `m3u8-rs`, `serde_json` |

The provider browser holds the `File`; the server never sees uploads
(`POST /api/media/local` stays 410). Viewers fetch byte ranges through
`GET/HEAD /api/media/local/{id}?vt=&uid=`, which validates a viewer capability,
parses the `Range` header, serves 256 KiB blocks from the Valkey block cache,
and asks the provider over the WS fan-out for missing blocks.

Wire shapes (built/parsed directly, no WS schema import):

* S2C `local-media:read {requestId, localMediaId, start, end}`
* C2S `local-media:chunk {requestId, localMediaId, data?, error?}` (JSON with
  base64 `data`) or the binary fast path
  `u32 BE id-len || requestId || raw bytes`
* C2S `local-media:ready {localMediaId, name?, size?, contentType?, ready?}`
* C2S `local-media:abr:publish {parentLocalMediaId, durationSec, variants[1..8]}`

## `local/mod.rs`

Module declarations and re-exports:

```rust
pub mod blocks; pub mod hls; pub mod range; pub mod relay; pub mod serve; pub mod viewer;

pub use blocks::{BLOCK_BYTES, blocks_for_range};
pub use hls::{ABR_PUBLISH_MESSAGE_TYPE, ABR_READY_MESSAGE_TYPE, AbrPublish,
    AbrPublishError, AbrPublishFields, HLS_CONTENT_TYPE, HLS_MAX_AGE_SECS,
    MAX_VARIANTS, MIN_VARIANTS, SEGMENT_SECS, abr_ready_event, apply_abr_to_meta,
    master_playlist_text, parse_abr_publish, plan_segments, variant_playlist_text};
pub use range::{MAX_AGE_SECS, MAX_SINGLE_READ_BYTES, ParsedRange, RangeError,
    content_range_value, parse_range_header};
pub use relay::{ChunkError, ChunkMessage, ChunkOutcome, ChunkParseError,
    IncomingChunk, PendingChunks, ProviderTable, SocketId, encode_chunk_frame,
    local_media_read_event, local_media_read_event_for, parse_chunk_frame,
    parse_chunk_payload};
pub use viewer::{ValidateOutcome, hash_viewer_token, invalidate_viewer,
    issue_viewer_capability, mint_viewer_token, validate_viewer_capability};
```

## `local/blocks.rs`

| Item | Value / Signature | Purpose |
| --- | --- | --- |
| `BLOCK_BYTES` | `u64 = 262_144` | 256 KiB block size |
| `block_start_for` | `(offset: u64) -> u64` | `offset / BLOCK_BYTES * BLOCK_BYTES` |
| `blocks_for_range` | `(start, end) -> Vec<u64>` | Aligned starts of every block covering `[start, end]`; empty when `start > end`; the walk saturates and breaks on overflow |

Blocks live at `media:local:block:{id}:{start}` with a 1 h TTL; the set
`media:local:blocks:{id}` tracks existing starts (room deletion scans both
families). Binary bytes travel base64-encoded so only the string store API is
needed. No I/O in this file.

## `local/range.rs`

One single range only; multi-range is not served (blocks are an internal cache
detail). Semantics follow RFC 9110 §14.2 with a lenient fallback: a malformed
or multi-range header is ignored and serves 200 so players recover.

| Item | Value / Signature | Purpose |
| --- | --- | --- |
| `MAX_AGE_SECS` | `u64 = 15` | Range response max-age |
| `MAX_SINGLE_READ_BYTES` | `u64 = 256 * 1024` | One read serves at most one block |
| `ParsedRange` | `enum { Full, Ranged { start, end } }` | `end` is inclusive and clamped |
| `RangeError` | `enum { Unsatisfiable }` | Start past the end, inverted range, or any range on a zero-size file |
| `parse_u64` (private) | `(text) -> Option<u64>` | Trimmed ASCII digits only |
| `parse_range_header` | `(header: Option<&str>, size: u64) -> Result<ParsedRange, RangeError>` | See rules below |
| `content_range_value` | `(start, end, size) -> String` | `bytes {start}-{end}/{size}` (also the 416 `*/size` form) |

`parse_range_header` rules:

* No header → `Full`. `size == 0` with any header → `Unsatisfiable`.
* No `bytes=` prefix (unknown unit) → `Full`.
* A comma (multi-range) → `Full`.
* Suffix `bytes=-N`: `N == 0` → `Full`; else `start = size - N` (saturating),
  `end = size - 1`.
* `bytes=N-`: start `>= size` → `Unsatisfiable`; else `N..size-1`.
* `bytes=N-M`: unparsable start/end → `Full`; `M < N` → `Unsatisfiable`;
  else `N..min(M, size-1)`.

No side effects, no I/O.

## `local/viewer.rs`

A capability binds `(room_id, user_id)` to a random token and to the IP that
first uses it. It lives at `viewer:{room}:{user}` with a 3600 s TTL, refreshed
on every validated range hit.

| Item | Value / Signature | Purpose |
| --- | --- | --- |
| `VIEWER_TOKEN_BYTES` | `32` | Random bytes per token |
| `VIEWER_CAPABILITY_TTL_SECS` | re-export (3600 s) | TTL |
| `mint_viewer_token` | `() -> String` | 32 random bytes, URL-safe base64 without padding |
| `hash_viewer_token` | `(vt) -> String` | Lowercase hex SHA-256 |
| `ValidateOutcome` | `enum { Valid, Invalid }` | Range-request validation result |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `issue_viewer_capability` | `async (store, room_id, user_id) -> Result<String, ViewerError>` | Mints a token, stores `ViewerCapability { token_hash, user_id, room_id, bound_ip: "" }`, returns the raw token | Valkey write | `ViewerError` |
| `validate_viewer_capability` | `async (store, room_id, user_id, vt, client_ip) -> Result<ValidateOutcome, ViewerError>` | One `media.viewer_bind` round trip: binds on first use, requires a match afterwards, refreshes the TTL on success | Valkey | `ViewerError` |
| `invalidate_viewer` | `async (store, room_id, user_id) -> Result<(), ViewerError>` | Deletes one capability | Valkey delete | `ViewerError` |

Binding on first HTTP use exists because the WS join path never sees the peer
address: minting stores an empty `bound_ip`, validation locks it to the first
request IP, later IPs fail. Owner presence never invalidates capabilities; only
an explicit single-viewer or room sweep does.

## `local/relay.rs`

Provider channel. Each in-flight request parks a `oneshot` sender in
`PendingChunks` keyed by `requestId`; the provider's chunk completes it. A
request with no answer inside the route's timeout 504s.

| Item | Shape | Purpose |
| --- | --- | --- |
| `SocketId` | `type u64` | Mirrors the WS socket id |
| `ChunkResult` | `Result<Vec<u8>, ChunkError>` | Delivered result |
| `ChunkError` | `enum { Timeout, Provider(String) }` | Why a provider read failed |
| `PendingChunks` | `{ inner: Arc<Mutex<HashMap<String, oneshot::Sender<ChunkResult>>>> }`, `Clone, Default` | In-flight requests |
| `ProviderEntry` (private) | `{ owner_user_id, sockets: HashSet<SocketId> }` | One media's serving sockets |
| `ProviderTable` | `{ inner: Arc<Mutex<HashMap<(String,String), ProviderEntry>>> }`, `Clone, Default` | In-process presence keyed by `(room_id, media_id)`; owned by the WS state |
| `ChunkMessage<'a>` | `{ request_id, local_media_id: Option<&str>, data: Option<&str>, error: Option<&str> }` | Media-owned view the WS transport adapts into |
| `IncomingChunk` | `{ request_id, local_media_id, bytes }` | Parsed chunk |
| `ChunkOutcome` | `enum { Data(IncomingChunk), ProviderError { request_id, message } }` | Parsed payload, error form included |
| `ChunkParseError` | `enum { BadPayload }` | Rejection reason |

| Method / function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `PendingChunks::begin` | `(&self) -> (String, oneshot::Receiver<ChunkResult>)` | 16 random bytes as 32 hex chars; parks the sender | lock | none |
| `PendingChunks::complete` | `(&self, request_id, result) -> bool` | Removes and sends; `false` for a late, duplicate or unknown chunk | lock | none |
| `PendingChunks::cancel` | `(&self, request_id)` | Removes without answering (timeout cleanup) | lock | none |
| `PendingChunks::pending_count` | `(&self) -> usize` | In-flight count (tests prove no leaks) | lock | none |
| `ProviderTable::mark_ready` | `(&self, room_id, media_id, owner_user_id, socket)` | Adds the socket, updates the owner | lock | none |
| `ProviderTable::mark_unready` | `(&self, room_id, media_id, socket) -> bool` | Removes one socket; `true` when presence hit zero (entry removed) | lock | none |
| `ProviderTable::socket_gone` | `(&self, socket) -> Vec<(String,String,String)>` | Removes the socket everywhere; returns `(room, media, owner)` triples that hit zero (need viewer invalidation) | lock | none |
| `ProviderTable::is_online` / `owner_of` | `(&self, room_id, media_id) -> bool` / `-> Option<String>` | Presence / owner | lock | none |
| `local_media_read_event` | `(room_id, request_id, local_media_id, start, end) -> serde_json::Value` | S2C event with `targetUserId: ""` | none | none |
| `local_media_read_event_for` | `(room_id, owner_user_id, request_id, local_media_id, start, end) -> Value` | Same with the owner as target | none | none |
| `parse_chunk_payload` | `(ChunkMessage<'_>) -> Result<ChunkOutcome, ChunkParseError>` | Rejects a whitespace-only `requestId`; an `error` field yields `ProviderError`; otherwise requires a non-blank media id and base64 `data` (STANDARD engine) | none | `BadPayload` |
| `encode_chunk_frame` | `(request_id, bytes) -> Vec<u8>` | `u32 BE id-len` (saturates at `u32::MAX`) + id + bytes | none | none |
| `parse_chunk_frame` | `(frame) -> Result<IncomingChunk, ChunkParseError>` | Rejects short frames, overflowing lengths, bad UTF-8, blank ids; `local_media_id` stays empty (delivery is keyed by `request_id`) | none | `BadPayload` |

Error replies have no binary form; they stay on the JSON path. Malformed binary
frames are dropped, not closed, so one bad block cannot kill the provider
socket. Zero polling: `complete`/`cancel` remove the entry.

## `local/serve.rs`

| Item | Shape | Purpose |
| --- | --- | --- |
| `RangeService` | `{ store, events: broadcast::Sender<FanoutEvent>, pending: PendingChunks, providers: ProviderTable, provider_timeout: Duration }`, `Clone, Debug` | Everything a range read needs; `events` is the realtime fan-out sender |
| `RangeRefusal` | `enum { InvalidCapability, ConnectInfoMissing, NotFound, StoreUnavailable, NotReady, OwnerOffline, RangeNotSatisfiable { size }, ProviderTimeout, ProviderError }` | Refusal the API maps to a status |
| `RangeKind` | `enum { Full, Partial }` | 200 vs 206 |
| `ServedRange` | `{ kind, start, end, size, content_type, bytes }` | A servable read |
| `FetchError` (private) | `enum { Timeout, Provider(String), Store(String) }` | Internal fetch failure |
| `PlannedSpan` (private) | `{ kind, start, end }` | Resolved span |
| `HlsRefusal` | `enum { Gate(RangeRefusal), VariantNotFound, NotReady }` | Playlist refusal |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `serve` | `async (service, media_id, vt, uid, client_ip, range) -> Result<ServedRange, RangeRefusal>` | `gate` → `planned_span` → `fetch_span`; builds the result | Valkey, fan-out, provider wait | `RangeRefusal` |
| `gate` | `async (service, media_id, vt, uid, client_ip) -> Result<LocalMediaMeta, RangeRefusal>` | Requires `vt` and `uid` (else `InvalidCapability`) and an IP (else `ConnectInfoMissing`); `meta_get` (miss → `NotFound`, error → `StoreUnavailable`); requires `ready` and a non-zero size (else `NotReady`); validates the capability (invalid → `InvalidCapability`, error → `StoreUnavailable`); requires `providers.is_online` (else `OwnerOffline`). Capabilities stay valid while the owner is away, so the answer is 410, not 403 | Valkey reads, capability bind/refresh | `RangeRefusal` |
| `master_playlist` | `async (service, media_id, vt, uid, client_ip) -> Result<String, RangeRefusal>` | `gate`, re-extract `vt`/`uid`, `master_playlist_text` | as `gate` | `RangeRefusal` |
| `variant_playlist` | `async (service, media_id, variant_id, vt, uid, client_ip) -> Result<String, HlsRefusal>` | `gate`; with ABR, the variant must exist with a positive size (`VariantNotFound` / `NotReady`); without ABR the only valid variant id is the media id (size from meta, duration `SEGMENT_SECS`); builds `variant_playlist_text` | as `gate` | `HlsRefusal` |
| `planned_span` (private) | `(range, size) -> Result<PlannedSpan, RangeRefusal>` | `Full` → `0..size-1`; `Ranged` clamped so a partial read never exceeds `MAX_SINGLE_READ_BYTES` (the API answers 206 with the capped `Content-Range`); `Unsatisfiable` → `RangeNotSatisfiable { size }` | none | `RangeNotSatisfiable` |
| `fetch_span` (private) | `async (service, meta, span) -> Result<Vec<u8>, RangeRefusal>` | `fetch_bytes` with failures mapped to `ProviderTimeout`, `ProviderError`, `StoreUnavailable`; provider/cache details logged | as `fetch_bytes` | mapped refusals |
| `fetch_bytes` (private) | `async (service, meta, start, end) -> Result<Vec<u8>, FetchError>` | For each block start: `media.block_get` (hit → bytes, miss → `read_block_from_provider`, error → `Store`); slices `start..=end` out of each block; a short or misplaced block is `FetchError::Timeout` | Valkey reads, provider reads | `FetchError` |
| `read_block_from_provider` (private) | `async (service, meta, block_start) -> Result<Vec<u8>, FetchError>` | End = `min(block_start + BLOCK_BYTES - 1, size - 1)`; `pending.begin`; `events.send(FanoutEvent::room(... local_media_read_event_for(...)))` (dropped when no socket is subscribed → timeout); waits `provider_timeout` on the receiver; always `pending.cancel`; a provider error maps to `ProviderError`, empty bytes to `Timeout`; a received block is written with `media.block_put` | broadcast send, timer, Valkey write | `FetchError` |
| `log_provider_failure` / `log_cache_failure` (private) | `(media, detail)` | `tracing::warn!` | log | none |

```mermaid
sequenceDiagram
  participant V as Viewer HTTP
  participant S as serve
  participant R as Valkey blocks
  participant F as Fanout
  participant P as Provider browser
  V->>S: GET range vt uid
  S->>S: gate (capability, meta, presence)
  S->>R: block_get
  alt cached
    R-->>S: block
  else miss
    S->>F: local-media:read target owner
    F->>P: event
    P-->>S: local-media:chunk
    S->>R: block_put
  end
  S-->>V: 200/206 bytes
```

## `local/hls.rs`

C2S `local-media:abr:publish` validation, storage on the parent meta, and the
two playlist texts. Playlists are written with `m3u8-rs` (6.0.1), never by
hand. Segment bytes are approximated: fixed 6 s slices mapped to bytes via
`sizeBytes / durationSec` (no container index; `media-seek` is only a
transitive dependency).

| Item | Value | Meaning |
| --- | --- | --- |
| `ABR_PUBLISH_MESSAGE_TYPE` | `local-media:abr:publish` | C2S publish |
| `ABR_READY_MESSAGE_TYPE` | `local-media:ready` | S2C stored reply |
| `MIN_VARIANTS` / `MAX_VARIANTS` | `1` / `8` | Variant count |
| `MAX_LABEL_CHARS` | `64` | Label cap |
| `MAX_HEIGHT_PX` | `4320` | Height bound |
| `MAX_DURATION_SECS` | `7 * 24 * 3600` | Duration bound |
| `SEGMENT_SECS` | `6.0` | Segment length |
| `HLS_MAX_AGE_SECS` | `5` | Playlist cache max-age |
| `HLS_CONTENT_TYPE` | `application/vnd.apple.mpegurl` | Both HLS routes |

| Item | Shape | Purpose |
| --- | --- | --- |
| `AbrPublish` | `{ parent_id, duration_sec: f64, variants: Vec<AbrVariant> }` | Validated publish |
| `AbrPublishError` | `struct AbrPublishError(pub &'static str)` | Rejection reason, surfaced as `invalid_payload` |
| `AbrPublishFields<'a>` | `{ parent_local_media_id, duration_sec, variants: &'a [AbrVariant] }` | Media-owned view the WS transport adapts into |
| `SegmentPlan` | `{ offset, length, duration }` | One planned segment |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `parse_abr_publish` | `(AbrPublishFields) -> Result<AbrPublish, AbrPublishError>` | Parent id trimmed, non-empty, ≤128 chars (`bad_parent`); duration finite, > 0, ≤ max (`bad_duration`); 1–8 variants (`bad_variant_count`); each via `parse_variant`; duplicate ids (`duplicate_variant_id`) and heights (`duplicate_height`) rejected | none | reasons above |
| `parse_variant` (private) | `(&AbrVariant) -> Result<AbrVariant, AbrPublishError>` | Id trimmed 1..=128 (`bad_variant_id`); height 1..=4320 (`bad_height`); bandwidth 1..=`MAX_BANDWIDTH_BPS` (`bad_bandwidth`); label ≤64 chars (`bad_label`); `sizeBytes` when present must be 1..=`MAX_VARIANT_BYTES` (`bad_size`); name ≤256 (`bad_name`); MIME trimmed and dropped when empty or >128 | none | reasons |
| `apply_abr_to_meta` | `(&mut LocalMediaMeta, &AbrPublish)` | Sets `abr = AbrInfo { status: "ready", duration_sec, variants }` on the caller's record (the caller persists it) | none | none |
| `abr_ready_event` | `(room_id, parent_id) -> Value` | S2C `local-media:ready { roomId, localMediaId, ready: true }` | none | none |
| `encode_query_value` (private) | `(value) -> String` | Percent-encode everything except unreserved ASCII | none | none |
| `variant_uri` | `(parent_id, variant_id, vt, uid) -> String` | `/api/media/local/{parent}/hls/{variant}?vt=…&uid=…` | none | none |
| `segment_uri` | `(media_id, vt, uid) -> String` | `/api/media/local/{id}?vt=…&uid=…` | none | none |
| `codecs_from_mime` (private) | `(Option<&str>) -> Option<String>` | RFC 6381 `codecs="…"` parameter only | none | none |
| `estimated_width` (private) | `(height) -> u64` | 16:9 estimate, rounded down to an even number | none | none |
| `master_variant` (private) | `(parent_id, variant_id, height, bandwidth, codecs, vt, uid) -> VariantStream` | BANDWIDTH always; RESOLUTION/CODECS when known | none | none |
| `master_playlist_text` | `(parent_id, parent_mime, abr: Option<&AbrInfo>, vt, uid) -> String` | With ABR: one variant per rendition. Without: a single variant wrapping the parent file at 2 Mbit/s, no resolution | none | none (writer errors ignored; ASCII output, lossy UTF-8 conversion) |
| `plan_segments` | `(size_bytes, duration_sec) -> Vec<SegmentPlan>` | Empty for zero size or non-finite/non-positive duration; `count = ceil(duration / 6).max(1)`; byte boundaries `index*size/count .. (index+1)*size/count`; durations 6 s and a shorter last one (min 0.1) | none | none |
| `variant_playlist_text` | `(media_id, size_bytes, duration_sec, vt, uid) -> String` | VOD media playlist (version 4, `target_duration = 6`, `end_list`): each segment points at the range route with a `ByteRange` | none | none |
