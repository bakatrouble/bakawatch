# Local-file relay (L01)

Files: `crates/media/src/local/mod.rs`, `blocks.rs`, `range.rs`, `viewer.rs`,
`relay.rs`, `serve.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `mod.rs` | module inventory, re-exports | the submodules |
| `blocks.rs` | block size and range→block math | none |
| `range.rs` | `Range` parsing, `Content-Range` text | none |
| `viewer.rs` | viewer capability token mint/hash/validate | `base64`, `rand`, `sha2`, `bakawatch_store` (`Store`, `media::{ViewerCapability, ViewerError}`, `valkey::VIEWER_CAPABILITY_TTL_SECS`) |
| `relay.rs` | pending chunk table, provider presence, chunk wire parsing | `base64`, `rand`, `serde_json`, `tokio::sync::oneshot`, `std::collections` |
| `serve.rs` | `RangeService`, the read gate, block assembly | `std::net::IpAddr`, `std::time::Duration`, `bakawatch_schema::shared::FanoutEvent`, `tokio::sync::broadcast`, `range`, `relay`, `viewer`, `bakawatch_store::repos::media::LocalMediaMeta` |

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

## `local/mod.rs`

Module declarations and re-exports:

```rust
pub mod blocks; pub mod range; pub mod relay; pub mod serve; pub mod viewer;

pub use blocks::{BLOCK_BYTES, blocks_for_range};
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
| `ProviderTable::is_online` | `(&self, room_id, media_id) -> bool` | Presence (any socket serves the media id in the room) | lock | none |
| `local_media_read_event` | `(room_id, request_id, local_media_id, start, end) -> ServerMessage` | S2C `local-media:read` with `targetUserId: ""` | none | none |
| `local_media_read_event_for` | `(room_id, owner_user_id, request_id, local_media_id, start, end) -> ServerMessage` | Same with the owner as target | none | none |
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

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `serve` | `async (service, media_id, vt, uid, client_ip, range) -> Result<ServedRange, RangeRefusal>` | `gate` → `planned_span` → `fetch_span`; builds the result | Valkey, fan-out, provider wait | `RangeRefusal` |
| `gate` | `async (service, media_id, vt, uid, client_ip) -> Result<LocalMediaMeta, RangeRefusal>` | Requires `vt` and `uid` (else `InvalidCapability`) and an IP (else `ConnectInfoMissing`); `meta_get` (miss → `NotFound`, error → `StoreUnavailable`); requires `ready` and a non-zero size (else `NotReady`); validates the capability (invalid → `InvalidCapability`, error → `StoreUnavailable`); requires `providers.is_online` (else `OwnerOffline`). Capabilities stay valid while the owner is away, so the answer is 410, not 403 | Valkey reads, capability bind/refresh | `RangeRefusal` |
| `planned_span` (private) | `(range, size) -> Result<PlannedSpan, RangeRefusal>` | `Full` → `0..size-1`; `Ranged` clamped so a partial read never exceeds `MAX_SINGLE_READ_BYTES` (the API answers 206 with the capped `Content-Range`); `Unsatisfiable` → `RangeNotSatisfiable { size }` | none | `RangeNotSatisfiable` |
| `fetch_span` (private) | `async (service, meta, span) -> Result<Vec<u8>, RangeRefusal>` | `fetch_bytes` with failures mapped to `ProviderTimeout`, `ProviderError`, `StoreUnavailable`; provider/cache details logged | as `fetch_bytes` | mapped refusals |
| `fetch_bytes` (private) | `async (service, meta, start, end) -> Result<Vec<u8>, FetchError>` | For each block start: `media.block_get` (hit → bytes, miss → `read_block_from_provider`, error → `Store`); slices `start..=end` out of each block; a short or misplaced block is `FetchError::Timeout` | Valkey reads, provider reads | `FetchError` |
| `read_block_from_provider` (private) | `async (service, meta, block_start) -> Result<Vec<u8>, FetchError>` | End = `min(block_start + BLOCK_BYTES - 1, size - 1)`; `pending.begin`; `events.send(FanoutEvent::room_target(... local_media_read_event_for(...)))` (dropped when no socket is subscribed → timeout); waits `provider_timeout` on the receiver; always `pending.cancel`; a provider error maps to `ProviderError`, empty bytes to `Timeout`; a received block is written with `media.block_put` | broadcast send, timer, Valkey write | `FetchError` |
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
