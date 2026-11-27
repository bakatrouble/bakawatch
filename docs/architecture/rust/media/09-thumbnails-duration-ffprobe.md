# Thumbnails, ffprobe, duration policy, SponsorBlock

Files: `crates/media/src/thumbnail/mod.rs`, `thumbnail/keys.rs`,
`crates/media/src/ffprobe.rs`, `crates/media/src/duration.rs`,
`crates/media/src/sponsorblock.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `thumbnail/mod.rs` | disk cache, single-flight guard, ffmpeg generation | `bakawatch_egress::guard`, `bakawatch_egress::endpoint::proxy_url`, `crate::ffprobe::probe_attached_pic`, `thumbnail::keys`, `tokio::fs`, `tokio::process`, `std::sync::LazyLock/Mutex` |
| `thumbnail/keys.rs` | cache key, served URL, key validation, frame offset | `bakawatch_store::repos::tokens::url_sha256_hex` |
| `ffprobe.rs` | every ffprobe read | `easy-ffprobe`, `url`, `tokio::time`, `bakawatch_egress::endpoint::proxy_url` |
| `duration.rs` | duration acceptance policy | `bakawatch_egress::guard`, `crate::ffprobe::{probe_duration, DurationError}` |
| `sponsorblock.rs` | segment fetch, video-id parsing, `enrich_resolved` | `bakawatch_schema::room::{SPONSOR_CATEGORIES, SponsorSegment}`, `serde`, `serde_json`, `url`, `crate::model::ResolvedMedia`, `crate::upstream::upstream_buffered_client`, `tokio::time`, `reqwest` |

## `thumbnail/keys.rs`

Pure key/URL/offset helpers.

| Function | Signature | Rules |
| --- | --- | --- |
| `thumbnail_key` | `(source_url) -> String` | Lowercase hex SHA-256 (via `store::tokens::url_sha256_hex`); never contains the URL |
| `thumbnail_url` | `(key) -> String` | `/api/thumbnails/{key}` |
| `is_valid_key` | `(key) -> bool` | Exactly 64 ASCII hex characters; the route rejects anything else, so keys cannot escape the cache dir |
| `offset_secs` | `(Option<f64>) -> f64` | 10 % of a known finite duration when that is > 1 s, clamped to 10 s; otherwise 1.0 |

## `thumbnail/mod.rs`

Builds one JPEG into a disk cache for progressive video URLs that have no
client-side thumbnail. The fetch URL is always the item's playable URL and only
when it is a direct upstream `http(s)` URL; relay items (same-origin proxy URLs)
and YouTube/Vimeo brands are never given to ffmpeg/ffprobe.

| Item | Value / Shape | Purpose |
| --- | --- | --- |
| `THUMBNAIL_WIDTH` | `320` | Output width; height follows aspect |
| `ffmpeg::GENERATION_TIMEOUT` | `25 s` | Per-run ffmpeg budget including spawn and image build (module `crate::ffmpeg`) |
| `ffmpeg::IO_TIMEOUT_USEC` (private) | `"10000000"` | ffmpeg `-timeout` in µs (10 s) |
| `THUMBNAIL_CACHE_CONTROL` | `public, max-age=31536000, immutable` | Keys are content-addressed |
| `GenerateError` | `enum { Blocked(String), Ffmpeg(String) }` | `Blocked` fires before any process spawns |
| `ThumbnailSource` | `enum { CoverArt, Frame }` | Logs/tests only; key, route and payload are identical |
| `ThumbnailCache` | `{ dir: PathBuf, inflight: Arc<Mutex<HashSet<String>>> }`, `Clone, Debug, Default` | Disk cache + per-item single-flight |
| `GenerationGuard` | `{ cache, key }`, `Debug` | Held while one item generates; dropping releases the slot |

| Method / function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `cache_dir` | `() -> PathBuf` | `THUMBNAIL_CACHE_DIR` when set, else `<temp>/bakawatch-thumbnails` | reads env | none |
| `ThumbnailCache::new` | `(dir) -> Self` | Empty in-flight set | none | none |
| `ThumbnailCache::shared` | `() -> &'static Self` | Process-wide `LazyLock` over `cache_dir` | first call reads env | none |
| `ThumbnailCache::dir` | `(&self) -> &Path` | Cache dir | none | none |
| `ThumbnailCache::path_for_key` | `(&self, key) -> Option<PathBuf>` | `dir/{key}.jpg` only for a valid key | none | none |
| `ThumbnailCache::cached_path` | `(&self, key) -> Option<PathBuf>` | Path when the JPEG exists (`is_file`) | stat | none |
| `ThumbnailCache::read_cached` | `async (&self, key) -> Option<Vec<u8>>` | Reads the cached file | fs read | `None` |
| `ThumbnailCache::try_acquire` | `(&self, key) -> Option<GenerationGuard>` | Claims the single-flight slot; `None` when a generation is already running | lock | none |
| `ThumbnailCache::release` | `(&self, key)` | Releases the slot (also on guard drop) | lock | none |
| `GenerationGuard::drop` | `drop(&mut self)` | Releases the slot | lock | none |
| `generate_thumbnail` | `async (fetch_url, duration_secs: Option<f64>, out: &Path, allow, dns) -> Result<ThumbnailSource, GenerateError>` | See below | **SSRF DNS**, fs writes, **ffprobe and ffmpeg subprocesses** | `Blocked`, `Ffmpeg` |
| `ffmpeg::run_to_jpeg` | `async (args: &[String], tmp: &Path) -> Result<(), String>` (argument builders: `ffmpeg::cover_art_args`, `ffmpeg::frame_args`) | Runs ffmpeg (with `-http_proxy <egress>` first when the endpoint is installed, so HTTP input reads use the guard), waits under `GENERATION_TIMEOUT`, kills on timeout (`start_kill`), requires a JPEG SOI (`0xFF 0xD8`), removes `tmp` on failure | **subprocess**, timer, fs | `Ffmpeg` |
| `publish` (private) | `async (tmp, out) -> Result<(), GenerateError>` | Renames the staged file into the cache | fs rename | `Ffmpeg("cache publish failed: …")` |

`generate_thumbnail` order:

1. SSRF gate (`assert_public_http_url_resolved_with_allowlist`); failure →
   `Blocked`, nothing spawns.
2. `create_dir_all(parent)`.
3. Stage file `out.with_extension("part.jpg")` (the `.jpg` suffix lets ffmpeg
   infer the muxer).
4. `probe_attached_pic(&checked)`; if an index is found, ffmpeg maps `0:{index}`,
   one frame, `scale=320:-1`, `-q:v 4`. Success → publish, return `CoverArt`.
   A broken attached picture falls through to the frame grab.
5. Frame grab: `-ss offset_secs(duration)`, `-timeout`, input is the checked
   URL, `-map 0:V` (real video streams only, so a detected-but-broken attached
   picture cannot shadow the fallback), one frame, same scale/quality.
6. Publish, return `Frame`.

Generation failure is a no-op on the item; the caller swallows the error.

## `ffprobe.rs`

Every ffprobe read in the crate: container duration and the attached-picture
stream index. There is no production binary-availability check; the unit tests
carry their own (see the test-support note below the table). Output is parsed
with `easy-ffprobe` (`-print_format json -show_format -show_streams -v quiet`); the workspace pins
a fork whose `VideoStream.level` is optional (PNG/MJPEG attached pictures),
whose async entry point type-checks, and whose async child sets
`kill_on_drop`.

| Item | Value / Signature | Purpose |
| --- | --- | --- |
| `PROBE_TIMEOUT` | `15 s` | Process budget for one read |
| `PROBE_SIZE_BYTES` (private) | `5 * 1024 * 1024` | `-probesize` |
| `ANALYZE_DURATION` (private) | `5 s` | `-analyzeduration` |
| `DurationError` | `enum { Blocked(String), Probe(String) }` | `"blocked URL: {0}"`, `"probe failed: {0}"` |
| `probe_duration` | `async (target) -> Result<f64, DurationError>` | `run`, then `format.duration`; absent → `Probe("ffprobe reported no duration")` |
| `probe_attached_pic` | `async (url: &Url) -> Option<u32>` | `run(url)` and `attached_pic_index`; any failure is `None` |
| `run` (private) | `async (target) -> Result<FfProbe, String>` | `probe_config(endpoint::proxy_url())`, `tokio::time::timeout(PROBE_TIMEOUT, easy_ffprobe::ffprobe_async_config(...))`; timeout → "ffprobe timed out" |
| `probe_config` (private) | `(proxy: Option<String>) -> easy_ffprobe::Config` | Timeout = `PROBE_TIMEOUT`, probesize, analyzeduration, protocol whitelist `http,https,tls,tcp` (plus `httpproxy` when a proxy is set — ffmpeg opens HTTPS through it and the whitelist would refuse it otherwise); `http_proxy` when set |
| `attached_pic_index` | `(&FfProbe) -> Option<u32>` | First stream with `disposition.attached_pic == 1` whose index fits `u32` |

Test support (not in the library): `ffprobe_available` and `ffmpeg_available`
(`-version` probes) live in `crates/media/tests/unit/support.rs`. The standalone
`crates/media/tests/ffprobe_timeout.rs` binary carries its own copy of
`ffprobe_available`, so its only `ffprobe` child is the one under test.

Leniency: a stream body that fails to parse is kept as `Unknown` with its index
and disposition (so a later attached picture is still found); a stream without
a numeric index is dropped; a malformed `format` fails the whole document,
which is then a failed probe. No failure panics or becomes a response error.
ffmpeg bypasses `-http_proxy` for loopback destinations, so local test servers
are read directly.

## `duration.rs`

Server-side duration policy for items with no known length.

| Item | Value / Signature | Purpose |
| --- | --- | --- |
| `MAX_DURATION_SECS` | `f64 = 86_400.0` | 24 h, like the local-add bound |
| `probe_duration` | `async (fetch_url, allow, dns) -> Result<f64, DurationError>` | SSRF gate first (`Blocked`), then `ffprobe::probe_duration(checked)`, then `checked_duration` |
| `checked_duration` | `(secs: f64) -> Result<f64, DurationError>` | Finite, > 0, ≤ 24 h; else `Probe("duration out of range: {secs}")` |

Side effects: DNS lookup, one ffprobe subprocess. The module documents the same
DNS-rebind window as the thumbnail path: the hostname is resolved for the gate,
then resolved again by ffprobe's own HTTP client, so a hostile DNS could answer
differently between the lookups. No new mechanism is introduced for it.

## `sponsorblock.rs`

The pinned yt-dlp crate exposes no SponsorBlock field, so segments come from
the SponsorBlock `skipSegments` API by YouTube video id, fetched once per item
through the media egress. `MEDIA__SPONSORBLOCK_BASE_URL` selects the base; an
empty value turns the fetch off. Any failure leaves the item without segments.

| Item | Value / Shape | Purpose |
| --- | --- | --- |
| `FETCH_TIMEOUT` | `5 s` | Per-request budget (send and body separately) |
| `MAX_SEGMENTS` | `100` | Kept after sorting |
| `DEFAULT_API_BASE_URL` | `https://sponsor.ajay.app` | Default base |
| `SegmentTransport` | trait; `fn get(&self, url) -> impl Future<Output = Option<String>> + Send` | Injected transport |
| `ReqwestSegments` | `{ client }` | Transport over `upstream_buffered_client()` |
| `RawSegment` (private) | `{ segment: [f64; 2], category, action_type }`, `camelCase` | One response entry |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `ReqwestSegments::with_upstream` | `() -> Result<Self, reqwest::Error>` | Build the buffered egress client | TLS init | `reqwest::Error` |
| `impl SegmentTransport for ReqwestSegments::get` | `async (&self, url) -> Option<String>` | GET with 5 s send timeout and 5 s body timeout; non-success → `None` | network | `None` |
| `youtube_video_id` | `(source_url) -> Option<String>` | `youtu.be/{id}`; `youtube.com`/`m.youtube.com`/`youtube-nocookie.com` with `watch?v=`, `shorts/`, `embed/`, `live/`, `v/`; the id must be 11 chars of `[A-Za-z0-9_-]` | none | none |
| `is_video_id` (private) | `(id) -> bool` | 11 chars, alphanumeric or `_`/`-` | none | none |
| `parse_segments` | `(body: &str, duration_ms: Option<u64>) -> Vec<SponsorSegment>` | Non-array JSON → empty. Entries failing to deserialize, not `skip`, or in an unknown category are dropped one by one. Spans truncated to whole ms, clamped to the duration, sorted by start, truncated to 100 | none | none |
| `secs_to_ms` (private) | `(f64) -> Option<u64>` | Whole ms; `None` for negative/non-finite/out-of-range |
| `span` (private) | `(&RawSegment, Option<u64>) -> Option<SponsorSegment>` | `start >= limit` → `None`; `end <= start` → `None` |
| `request_url` | `(base, video_id) -> Option<String>` | `{base}/api/skipSegments?videoID=…&categories=<JSON array of SPONSOR_CATEGORIES>&actionType=skip`; base with a path prefix keeps it; invalid base → `None` |
| `fetch_segments` | `async <T: SegmentTransport>(transport, base, video_id, duration_ms) -> Vec<SponsorSegment>` | Builds the URL, fetches, parses; logs debug on invalid base or fetch failure and returns empty | network | none |
| `enrich_resolved` | `async (&mut ResolvedMedia, source_url, base: Option<&str>)` | No-op unless both a base and a YouTube id exist and the client builds; sets `resolved.sponsor_segments` | network | none surfaced |

`enrich_resolved` is called by the API/binary layer after resolve; the resolve
pipeline itself leaves `sponsor_segments` empty.
