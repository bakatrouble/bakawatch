# Resolve pipeline

Files: `crates/media/src/resolve/mod.rs`, `classify.rs`, `stream_plan.rs`,
`cors_probe.rs`, `direct_link.rs`, `enrich.rs`, `check.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `resolve/mod.rs` | `Extractor`, `ExtractFailure`, `ResolveInput`, pipeline stages, `resolve_media_source` | `cors_probe`, `ladder`, `paired_hls`, `stream_plan`, `classify`, `direct_link`, `captions`, `audio_tracks`, `chapters`, `jellyfin`, `crate::config`, `crate::ytdlp`, `bakawatch_egress::guard`, `bakawatch_schema::shared::PlaybackMode`, `bakawatch_telemetry::redact`, `tracing` |
| `classify.rs` | native/direct/MPEG-TS predicates, Jellyfin/Emby shaping | `url` |
| `stream_plan.rs` | `direct` vs `relay` policy, relay host list | `bakawatch_egress::guard::is_blocked_ip`, `bakawatch_schema::shared::PlaybackMode`, `url` |
| `cors_probe.rs` | probe transport trait, verdict cache, ACAO rules | `tokio::sync::Mutex`, `reqwest`, `crate::upstream::upstream_buffered_client` |
| `direct_link.rs` | generic-extractor fallback detection, content-type check | `super` (`ResolveFailure`), `cors_probe`, `crate::ytdlp::VideoInfo`, `bakawatch_telemetry::redact`, `tracing` |
| `enrich.rs` | caption enrichment core and spawner | `captions`, `ladder`, `super::{Extractor, TextTrack, is_native_provider}`, `tokio::spawn` |
| `check.rs` | playability report and messages | `std::sync::Arc`, `cors_probe`, `jellyfin`, `super` (`Extractor`, `ResolveFailure`, `ResolveInput`, `resolve_media_source`), `crate::config::JellyfinServer`, `bakawatch_egress::guard`, `bakawatch_schema::shared::PlaybackMode`, `url` |

The pipeline turns a pasted URL into `model::ResolvedMedia`. It performs no
global environment lookups: every dependency (extractor, CORS prober, DNS,
allowlist, Jellyfin servers) is borrowed through `ResolveInput`.

## Module inventory

| Module | Visibility | Purpose |
| --- | --- | --- |
| `audio_lang` | pub | Original-language audio predicate |
| `audio_tracks` | pub | `audioTracks[]` builder, pairable-audio picker |
| `captions` | pub | `textTracks[]` builder |
| `chapters` | pub | Chapter spans |
| `check` | pub | Playability report ("check this URL") |
| `classify` | private (helper re-exports) | URL classification |
| `cors_probe` | pub | CORS probe over the buffered egress client |
| `direct_link` | pub | Generic-extractor direct-link content check |
| `enrich` | pub | Background caption enrichment |
| `jellyfin` | pub | Jellyfin link branch |
| `ladder` | pub | Selectable ladder + yt-dlp args |
| `paired_hls` | pub | Split-AV HLS pairing, master parsing |
| `stream_plan` | pub | `direct` vs `relay` decision |
| `track_order` | pub | Shared track ordering |

Re-exports in `resolve/mod.rs`:

```rust
pub use crate::model::{AudioTrack, MediaStream, PairedAudio, PairedHls,
    PairedVideo, ResolveFailure, ResolvedMedia, SourceKind, TextTrack, TrackKind};
pub use self::classify::shape_jellyfin_emby;
pub(crate) use self::classify::{can_play_natively, has_direct_extension,
    is_native_provider, is_unsupported_mpeg_ts};
```

`shape_jellyfin_emby` is public because the test binary is a separate crate.

## `resolve/mod.rs`

### Trait `Extractor`

```rust
pub trait Extractor {
    fn extract(&self, url: &str, format_args: &[String])
        -> impl Future<Output = Result<VideoInfo, ExtractFailure>> + Send;
}
```

Injected metadata fetch. Production impl is `YtDlp` (`ytdlp/runner.rs`); tests
inject a fake so no network or binary is touched.

| Item | Purpose | Side effects | Errors |
| --- | --- | --- | --- |
| `impl Extractor for YtDlp::extract` | Opens a tracing span `ytdlp.extract` with a redacted media host, boxes and awaits `fetch_video_info`, logs `outcome=ok` with the format count or `outcome=failed` | Runs yt-dlp through `YtDlp` (semaphore permit, timeout, subprocess), network via the egress | Maps any `YtDlpError` into `ExtractFailure(e.to_string())` |

### Types

| Item | Shape | Purpose |
| --- | --- | --- |
| `ExtractFailure` | `pub struct ExtractFailure(pub String)` | yt-dlp failure as the pipeline sees it |
| `ResolveInput<'a, E, T>` | fields `url: &'a str`, `name: Option<&'a str>`, `allow: &'a AllowList`, `dns: &'a (dyn DnsLookup + Send + Sync)`, `extractor: &'a E`, `cors: &'a CorsProbe<T>`, `jellyfin: &'a [JellyfinServer]` | All pipeline inputs; nothing performs env lookups |
| `Extraction` (private) | `info: VideoInfo`, `selected: Selectable`, `paired: Option<PairedHls>` | Extraction stage output |
| `Playback` (private) | `url: String`, `streams`, `default_stream_id`, `mode: PlaybackMode` | Chosen stream for the response |

`ResolveInput`'s DNS is `dyn DnsLookup + Send + Sync` so the pipeline future
stays `Send` and axum handlers can await it.

### Functions

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `resolve_media_source` | `async <E: Extractor, T: ProbeTransport>(input: ResolveInput<'_, E, T>) -> Result<ResolvedMedia, ResolveFailure>` | The pipeline (below) | SSRF DNS lookup, Jellyfin HTTP, yt-dlp extract, CORS probe (all injected) | `SsrfBlocked`, `UnsupportedFormat`, `MetadataFailed`, `SourceUnreachable` |
| `resolve_jellyfin` | `async (url: &str, servers: &[JellyfinServer]) -> Option<Result<ResolvedMedia, ResolveFailure>>` | If `jellyfin::classify` matches, logs `branch=jellyfin` and resolves through the server API. Otherwise, a configured-server URL carrying an API key in an unsupported shape is refused (`MetadataFailed(UnsupportedLink)`) so the key cannot reach `source_url` or yt-dlp. `None` means "not a Jellyfin URL" | HTTP to the Jellyfin server via `jellyfin::resolve_link` | Propagates the Jellyfin branch's `ResolveFailure` |
| `native_fast_path` | `(input, shaped: &str, title: String) -> Option<ResolvedMedia>` | Returns a plan when `can_play_natively(shaped)` and not a native provider; logs `branch=native` with a redacted host | none | none |
| `native_media` | `(input_url, shaped, title) -> ResolvedMedia` | Builds the native plan: one `default` stream, `PlaybackMode::Direct`, `SourceKind::Native`, no tracks/chapters/sponsor data. `adaptive` is `has_direct_extension(shaped) && shaped.contains(".m3u8")` | none | none |
| `extract_streams` | `async (input, shaped) -> Result<Extraction, ResolveFailure>` | Builds `ytdlp_selection_args(1080)`, extracts, runs the generic direct-link content check, builds the ladder and the paired HLS, and rejects "no playable streams were found for this URL" when both are empty | extract + optional probe | `MetadataFailed`, `SourceUnreachable` |
| `browser_can_fetch` | `async (cors, paired: bool, playable_url) -> Result<bool, ResolveFailure>` | `paired` → `false` without a probe (paired masters are relay-only). Otherwise probes: `Allowed`→true, `Blocked`→false, `Unreachable`→`SourceUnreachable` | one or two probe requests | `SourceUnreachable` |
| `choose_playback` | `async (input, selected, paired: Option<&PairedHls>) -> Result<Playback, ResolveFailure>` | With a paired master, `paired_hls::apply_paired_master` supplies the playable URL/streams and the mode is always `Relay`. Otherwise the ladder's pick is used and `stream_plan::plan` decides `Direct`/`Relay` | CORS probe except on the paired path | as `browser_can_fetch` |
| `assembled_media` | `(info, playback, paired, source_url, title_fallback) -> ResolvedMedia` | Fills the final item: duration (`u64::try_from`), title (extractor title unless blank), author, `SourceKind::Extracted`, caption tracks, audio tracks, `is_live`, chapters. `thumbnail_url`, `unavailable_text_tracks` and `sponsor_segments` stay empty here | none | none |
| `log_extract_ok` / `log_extract_failed` | `(info: &VideoInfo)` / `()` | `tracing::debug!` of the extract outcome | log only | none |

### Pipeline order (`resolve_media_source`)

1. `assert_public_http_url_resolved_with_allowlist(input.url, dns, allow)`.
   Any error becomes `ResolveFailure::SsrfBlocked(e.to_string())`. The checked
   URL string is what the rest of the pipeline uses.
2. `resolve_jellyfin(&checked_url, input.jellyfin)`; `Some(outcome)` returns
   immediately.
3. `is_unsupported_mpeg_ts` → `UnsupportedFormat`.
4. `shape_jellyfin_emby` forces `VideoCodec=h264`, `AudioCodec=aac`,
   `SegmentContainer=ts` on Jellyfin/Emby HLS URLs.
5. `title_fallback = input.name.unwrap_or(input.url)`.
6. `native_fast_path`; if it returns a plan, that is the answer.
7. `extract_streams` → ladder + paired HLS.
8. `choose_playback` → playable URL, streams, mode.
9. `assembled_media` → `ResolvedMedia`.

A local share (`local-media:*`, `GET /api/media/local/{id}`) is not resolved
here: the provider browser holds the file, no URL is fetched, and the local
routes in [08-local-relay.md](08-local-relay.md) serve it. The resolver is only
for remote URLs.

```mermaid
flowchart TD
  A["input URL"] --> B{"SSRF gate"}
  B -->|error| B1["SsrfBlocked"]
  B -->|ok| C{"configured Jellyfin link?"}
  C -->|"yes"| C1["jellyfin resolve_link"]
  C -->|"keyed unsupported shape"| C2["MetadataFailed"]
  C -->|"no"| D{".ts / m2ts?"}
  D -->|"yes"| D1["UnsupportedFormat"]
  D -->|"no"| E["shape_jellyfin_emby"]
  E --> F{"direct extension and not native provider?"}
  F -->|"yes"| F1["native fast path: Direct"]
  F -->|"no"| G["yt-dlp extract"]
  G -->|"fail"| G1["MetadataFailed"]
  G --> H{"generic extractor fallback?"}
  H -->|"yes"| H1{"upstream content type media?"}
  H1 -->|"no"| H2["MetadataFailed"]
  H1 -->|"yes"| I["build ladder + pick paired HLS"]
  H -->|"no"| I
  I --> J{"streams or paired?"}
  J -->|"neither"| J1["MetadataFailed"]
  J -->|"yes"| K{"paired HLS?"}
  K -->|"yes"| K1["mode Relay, no probe"]
  K -->|"no"| L{"CORS probe"}
  L -->|"Allowed"| L1["Direct"]
  L -->|"Blocked"| L2["Relay"]
  L -->|"Unreachable"| L3["SourceUnreachable"]
  K1 --> M["ResolvedMedia"]
  L1 --> M
  L2 --> M
```

## `classify.rs`

Pure URL string predicates. No I/O.

| Item | Signature | Rules |
| --- | --- | --- |
| `NATIVE_HOSTS` | `pub(crate) const &[&str]` | `youtube.com`, `youtu.be`, `youtube-nocookie.com`, `vimeo.com` |
| `DIRECT_EXTS` | `pub(crate) const &[&str]` | `mp4, webm, m3u8, mpd, mp3, ogg, wav, flac, m4a, aac, weba, m4v, mov, ogv` |
| `is_native_provider` | `(raw_url: &str) -> bool` | Host equals or ends with `.{host}` for any native host (case-insensitive) |
| `has_direct_extension` | `(raw_url: &str) -> bool` | Path up to `?`/`#`, lowercased, last dot segment in `DIRECT_EXTS` |
| `can_play_natively` | `(raw_url: &str) -> bool` | `has_direct_extension \|\| is_native_provider` |
| `is_unsupported_mpeg_ts` | `(raw_url: &str) -> bool` | False if the path contains `.m3u8`; true for `.m2ts`, `.mts`, `.ts`; also true when the path ends with `/stream` and the `container` query value is `m2ts`, `ts` or `mpegts` |
| `looks_like_jellyfin_emby` | `(raw_url: &str) -> bool` | Requires `/videos/` or `/audio/` in the path; true when the path is HLS (`.m3u8`, `/main.m3u8`, `/master.m3u8`) or the query has `MediaSourceId`, `ApiKey` or `api_key` (Jellyfin 12.4 rejects `api_key` but both spellings still mark the path) |
| `shape_jellyfin_emby` | `(raw_url: &str) -> String` | No-op unless `looks_like_jellyfin_emby`; otherwise removes any existing `VideoCodec`/`AudioCodec`/`SegmentContainer` (case-insensitive) and appends `h264`/`aac`/`ts`, one key at a time, preserving other pairs |

No errors; unparseable URLs fall through to the input unchanged (`false`,
`raw_url.to_owned()`).

## `stream_plan.rs`

| Item | Signature | Purpose |
| --- | --- | --- |
| `RELAY_HOST_SUFFIXES` (private) | `&[&str]` = `soundcloud.com`, `sndcdn.com`, `soundcloud.cloud` | Hosts that pass a CORS probe but still reject browser playback (hotlink Referer, signed cookies, CDN ACL) |
| `host_requires_relay` | `(raw_url: &str) -> bool` | True for a literal private/loopback IP (via `guard::is_blocked_ip`) or a SoundCloud-family host (exact or `.{suffix}`). Unparseable URLs → `false` (the SSRF gate already rejected them) |
| `plan` | `(playable_url, source_url, is_native_provider: bool, cors_allowed: bool) -> PlaybackMode` | Native provider → `Direct`; either URL host requires relay → `Relay`; else CORS allowed → `Direct`, otherwise `Relay` |

`plan` checks **both** the playable URL and the source URL, because a
SoundCloud page URL with a generic CDN playable URL still needs the relay.

## `cors_probe.rs`

A synthetic `Origin` request against the upstream, HEAD then GET, requiring a
real ACAO match. Transport is `upstream_buffered_client()` (5 s connect, 30 s
total); each probe attempt has its own 4 s budget.

| Item | Shape | Notes |
| --- | --- | --- |
| `PROBE_ORIGIN` | `&str` = `https://playback.bakawatch.local` | Fixed so ACAO matching is deterministic |
| `PROBE_TIMEOUT` | `Duration` = 4 s | Per HTTP verb |
| `CACHE_TTL` (private) | 60 s | Process-local only, never Valkey |
| `Verdict` | `Allowed`, `Blocked`, `Unreachable` | `Blocked` = reachable but no usable ACAO; `Unreachable` = refused even through the relay lens |
| `ProbeMethod` | `Head`, `Get` | |
| `ProbeResponse` | `status: u16`, `allow_origin`, `content_type` | Minimal surface; `content_type` is used only by the direct-link check |
| `trait ProbeTransport` | `fetch(&self, method, url) -> impl Future<Output = Option<ProbeResponse>> + Send` | `None` on transport failure |
| `ReqwestTransport` | `{ client: reqwest::Client }` | |
| `CorsProbe<T>` | `{ transport: T, cache: Mutex<HashMap<String,(Instant,Verdict)>> }` | `tokio::sync::Mutex` |

| Method | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `ReqwestTransport::with_upstream` | `() -> Result<Self, reqwest::Error>` | Build from `upstream_buffered_client()` | TLS init | `reqwest::Error` |
| `ReqwestTransport::fetch` | `async (&self, method, url) -> Option<ProbeResponse>` | Sends `Origin: PROBE_ORIGIN` and `Range: bytes=0-1`, 4 s timeout, reads ACAO and content-type; drains a tiny GET body for connection reuse | network | `None` on timeout/transport failure |
| `CorsProbe::new` | `(transport: T) -> Self` | Empty cache | none | none |
| `CorsProbe::probe` | `async (&self, url) -> Verdict` | Cached verdict when fresh; else `probe_fresh` and insert | network (on miss); writes the cache | none (failures become verdicts) |
| `CorsProbe::content_type` | `async (&self, url) -> Option<String>` | HEAD then GET; first success status with a content-type wins | network | `None` when inconclusive |
| `CorsProbe::cached` (private) | `async (&self, url) -> Option<Verdict>` | Fresh entry only (TTL 60 s) | lock | none |
| `CorsProbe::probe_fresh` (private) | `async (&self, url) -> Verdict` | HEAD first; `None` classification falls to GET. GET transport failure → `Blocked` if HEAD succeeded, else `Unreachable`. GET success without ACAO → `Blocked` | network | none |

Free functions:

| Function | Signature | Rules |
| --- | --- | --- |
| `acao_allows_browser_playback` | `(Option<&str>) -> bool` | Only `*` or exactly `PROBE_ORIGIN`; empty and `null` are rejected; never a substring match |
| `is_unreachable_status` (private) | `(u16) -> bool` | `401, 403, 404, 410` or `>= 500` |
| `is_success_status` (private) | `(u16) -> bool` | `200, 206, 304` |
| `classify` (private) | `(Option<&ProbeResponse>) -> Option<Verdict>` | `405/501` → `None` (try other verb); unreachable status → `Unreachable`; non-success → `None`; success with ACAO → `Allowed`; success without ACAO → `None` (HEAD is inconclusive — many CDNs attach CORS on GET only) |

## `direct_link.rs`

When yt-dlp's generic extractor cannot parse a body as HTML it returns the
input URL as a "direct video link". The body may still be text, so the
pipeline verifies the claim by content type.

| Item | Signature | Purpose |
| --- | --- | --- |
| `UNKNOWN_EXT` (private) | `"bin"` | `Extension::Unknown` as the crate spells it |
| `GENERIC_EXTRACTOR` (private) | `"generic"` | yt-dlp extractor id |
| `MANIFEST_TYPES` (private) | 3 mpegurl/DASH types | Browser-playable non-`video/*` types |
| `GENERIC_BINARY_TYPES` (private) | `application/octet-stream`, `binary/octet-stream` | Accepted; the bytes decide |
| `is_generic_direct_link` | `(info: &VideoInfo, url: &str) -> bool` | True when the extractor is `generic` and either the formats list is empty (the crate drops the single top-level record) or exactly one format whose URL is the input and whose ext is `bin` |
| `content_type_is_media` | `(content_type: &str) -> bool` | Essence only (split at `;`, trimmed, lowercase): `video/*`, `audio/*`, a manifest type, or an octet-stream type |
| `verify_serves_media` | `async (cors: &CorsProbe<T>, url) -> Result<(), ResolveFailure>` | `cors.content_type(url)`; `None` is inconclusive → `Ok`. Non-media → `MetadataFailed("this URL is not a media file (upstream Content-Type: {ct})")` and a debug log `branch=direct-link` |

## `enrich.rs`

Native-provider items resolve through the iframe fast path and carry no caption
tracks. Enrichment runs one extra extract when `YOUTUBE_CAPTION_ENRICH` is on
(API config, default false).

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `enrich_captions` | `async <E: Extractor>(url, enabled: bool, extractor: &E) -> Option<Vec<TextTrack>>` | Returns `None` without an extract when disabled or not a native provider; on success `Some(build_text_tracks(...))`; on failure logs a warning and returns `None` | one yt-dlp extract | none surfaced (logged) |
| `spawn_caption_enrichment` | `<E, F>(url: String, enabled, extractor: E, apply: F) -> JoinHandle<()>` where `E: Extractor + Send + Sync + 'static`, `F: FnOnce(Vec<TextTrack>) + Send + 'static` | `tokio::spawn`s `enrich_captions` and calls `apply` on `Some`; a failed enrichment leaves the stored item unchanged | **spawns a task**, runs yt-dlp | none surfaced |

## `check.rs`

The "is this URL playable in a room" report. The API crate maps the report to
its response schema.

| Item | Shape | Purpose |
| --- | --- | --- |
| `CheckDeps<E, T, D>` | `extractor: E`, `cors: Arc<CorsProbe<T>>`, `dns: D`, `allow: AllowList`, `jellyfin: Vec<JellyfinServer>` | Everything a check needs; manual `Clone` (requires `E: Clone`, `D: Clone`) |
| `Playable` | `url`, `title`, `playback_mode`, `duration_seconds`, `is_live`, `native`, `stream_count`, `message: &'static str` | Success report |
| `Unplayable` | `url`, `failure_reason: &'static str`, `message: String` | Failure report |
| `CheckReport` | `enum { Playable(Playable), Unplayable(Unplayable) }` | |
| `InvalidUrl` | unit struct | The input is not a usable http(s) URL |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `check` | `async <E: Extractor + Sync, T: ProbeTransport + Send + Sync, D: DnsLookup + Send + Sync>(deps, raw: &str, max_bytes: usize) -> Result<CheckReport, InvalidUrl>` | Rejects over-length input, normalizes a bare host, parses, requires http(s), runs `jellyfin::normalize_pasted` (a keyed unsupported link is `InvalidUrl`), then calls `resolve_media_source` and converts its outcome | Full resolve (network, yt-dlp, probes) | `InvalidUrl`; resolve failures become `CheckReport::Unplayable` |
| `normalize_check_url` | `(raw) -> Option<String>` | Trim; empty → `None`; no `://` → prefix `https://` | none | none |
| `is_native_provider` | `(raw_url) -> bool` | Local duplicate of the `classify` predicate with the same four hosts; `check.rs` defines its own instead of importing the `pub(crate)` re-export | none | none |
| `failure_code` (private) | `(&ResolveFailure) -> &'static str` | `SsrfBlocked`/`SourceUnreachable`→`source_unreachable`; `UnsupportedFormat`→`unsupported_format`; `MetadataFailed`→`metadata_failed` | none | none |
| `failure_message` (private) | `(&ResolveFailure) -> String` | Fixed sentences for SSRF and MPEG-TS; otherwise the inner message | none | none |
| `success_message` (private) | `(PlaybackMode, native: bool, is_live: bool) -> &'static str` | Native → "Supported natively — ready to sync in a room."; relay → "Playable via proxy — CORS is handled so rooms can sync it."; live → "Live stream detected — playable and syncable."; else "Playable — ready to sync in a room." | none | none |

A failure still returns `Ok(CheckReport::Unplayable(..))`; only a malformed
input is `Err(InvalidUrl)`.
