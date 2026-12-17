# Crate root, media model types, and configuration

Files: `crates/media/src/lib.rs`, `crates/media/src/model.rs`,
`crates/media/src/config.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `lib.rs` | module inventory, crate-boundary docs | the sibling modules it declares |
| `model.rs` | wire value types, `carries_api_key`, `is_youtube_timedtext_url`, `build_paired_master` | `bakawatch-schema` (`PlaylistChapter`, `SponsorSegment`, `PlaybackMode`), `serde`, `url`, `thiserror`, `std::fmt::Write` |
| `config.rs` | `MediaArgs`, Jellyfin settings, egress/yt-dlp config builders | `serde`, `thiserror`, `url`, `bakawatch-egress` (`config::{EgressConfig, ConfigError, DEFAULT_LISTEN}`), `crate::ytdlp::YtDlpConfig`, `crate::sponsorblock::DEFAULT_API_BASE_URL` |

## `lib.rs`

A documentation-only module file: no items except the `pub mod` list. It
declares the crate's boundary and the injected seams.

```rust
pub mod config;
pub mod duration;
pub mod ffprobe;
pub mod local;
pub mod model;
pub mod proxy;
pub mod resolve;
pub mod sponsorblock;
pub mod thumbnail;
pub mod upstream;
pub mod ytdlp;
```

| Module | Visibility | Purpose |
| --- | --- | --- |
| `config` | pub | `MediaArgs` and Jellyfin server settings |
| `duration` | pub | Duration acceptance policy over ffprobe |
| `ffprobe` | pub | ffprobe availability, duration, attached-picture probe |
| `local` | pub | Local-file relay, range route |
| `model` | pub | Wire value types shared by resolve and the API |
| `proxy` | pub | Media proxy, token mint, HLS rewrite |
| `resolve` | pub | URL classification and the resolve pipeline |
| `sponsorblock` | pub | SponsorBlock segment fetch |
| `thumbnail` | pub | Server-side thumbnail disk cache |
| `upstream` | pub | Media egress reqwest clients |
| `ytdlp` | pub | yt-dlp wrapper, locks, leases, metrics |

Side effects: none (no `static` initialisation, no I/O).

## `model.rs`

Pure serde value types plus three URL/HLS helpers. No I/O in this file; the
builders that need the extractor live in `resolve/`.

### Enums

| Item | Shape | Purpose |
| --- | --- | --- |
| `SourceKind` | `enum`, `Serialize`, `rename_all = "lowercase"` (moved to `bakawatch_schema::room`; the media crate imports it from there) | Which branch produced the resolution: `Native` (YouTube/Vimeo iframe path, no yt-dlp), `Direct` (direct file or shaped HLS without extract), `Extracted` (yt-dlp produced the ladder) |
| `TrackKind` | `enum`, lowercase | `Captions` (auto-generated) vs `Subtitles` (human-uploaded) |
| `ResolveFailure` | `enum`, `thiserror::Error`, `PartialEq, Eq` | Pipeline failure: `SsrfBlocked(String)`, `UnsupportedFormat`, `MetadataFailed(String)`, `SourceUnreachable(String)`; each has an `#[error(...)]` sentence. Messages: "URL blocked for security reasons: {0}", progressive MPEG-TS text, "no playable streams found: {0}", "media source unreachable: {0}" |

### Structs (all `Serialize`, `camelCase`)

| Item | Fields | Purpose |
| --- | --- | --- |
| `MediaStream` | `id`, `src`, `height: Option<u32>`, `label`, `codecs: Option<String>`, `adaptive: bool` | One selectable stream; `id` is `auto` for adaptive or the yt-dlp `format_id`; `src` is unminted when a relay is planned |
| `TextTrack` | `id`, `src`, `label`, `language`, `kind: TrackKind`, `track_type` (`#[serde(rename = "type")]`), `is_default`, `needs_mint` (skipped on the wire) | One playlist text track. `needs_mint` is server-internal and never serialised |
| `AudioTrack` | `id`, `label`, `language`, `is_default`, `auto_dubbed`, `src: Option<String>` (skipped when `None`), `streams: Vec<MediaStream>` (skipped when empty) | One audio rendition; `src` is set only for Jellyfin (a transcoded master with `AudioStreamIndex`); `streams` is that rendition's own quality ladder (Jellyfin); yt-dlp renditions play through the paired master |
| `PairedVideo` | `id`, `src`, `height`, `width: Option<u32>`, `bandwidth: u64`, `codec` | One H.264 video-only HLS rung |
| `PairedAudio` | `id`, `src`, `codec`, `language`, `label` | One shared AAC audio-only rendition |
| `PairedHls` | `videos: Vec<PairedVideo>`, `audios: Vec<PairedAudio>`, `master_playlist: String` | Ladder + audio renditions + generated master text |
| `ResolvedMedia` | 17 fields: `source_url`, `playable_url`, `title`, `author`, `duration_secs`, `playback_mode: PlaybackMode`, `source_kind`, `streams`, `default_stream_id`, `text_tracks`, `audio_tracks`, `is_live`, `paired_hls: Option<PairedHls>`, `thumbnail_url`, `unavailable_text_tracks: Vec<String>`, `chapters: Vec<PlaylistChapter>`, `sponsor_segments: Vec<SponsorSegment>` | The resolve output. `thumbnail_url` is upstream (Jellyfin `Images/Primary`), unminted; the mint step replaces it before storage |

`ResolvedMedia` is not `PartialEq` (only `Debug, Clone, Serialize`), unlike the
track types.

### Functions

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `carries_api_key` | `(src: &str) -> bool` | True when the URL query has `ApiKey`/`api_key` in any case. Such URLs are minted before reaching a browser | none | none (unparseable URL → `false`) |
| `is_youtube_timedtext_url` | `(src: &str) -> bool` | True for `http(s)://*.youtube.com/api/timedtext...`. Timedtext sends no ACAO header, so these are proxied same-origin by the mint layer | none | none (parse failure → `false`) |
| `build_paired_master` | `(videos: &[PairedVideo], audios: &[PairedAudio]) -> String` | Generate the paired master: header `#EXTM3U`/`#EXT-X-VERSION:3`/`#EXT-X-INDEPENDENT-SEGMENTS`, one `#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="audio"` per audio (default first, `"` in labels replaced by `'`, empty label → `Audio`), then one `#EXT-X-STREAM-INF` per video sorted tallest first, with `RESOLUTION` only when width > 0 and `AUDIO="audio"` | none | none; `write!` results are discarded (writing to `String` cannot fail) |

`build_paired_master` uses `audios.first()` for the default `default_codec`,
falling back to `mp4a.40.2` in a branch the comment calls unreachable.

## `config.rs`

### `JellyfinApiKey`

Newtype over `String`, `#[serde(transparent)]`, `Clone, Default, PartialEq,
Eq`. Manual `Debug` prints `<redacted>` so any derived `Debug` never leaks the
key.

| Item | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `JellyfinApiKey::new` | `(key: &str) -> Self` | Wrap a key; not trimmed here | none | none |
| `JellyfinApiKey::expose` | `(&self) -> &str` | Key text, for the outgoing `ApiKey` parameter only | none | none |
| `impl fmt::Debug` | `fmt(&self, f)` | Writes `<redacted>` | none | none |

### `JellyfinServer`

`struct { base_url: String, api_key: JellyfinApiKey }`, `Clone, Debug,
Deserialize, PartialEq, Eq`. Comment: the key is sent to the server only, never
to a browser or room member.

| Item | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `JellyfinServer::validated` | private `(self, index: usize) -> Result<Self, JellyfinConfigError>` | Validate one entry: non-empty trimmed key; base URL parses as absolute `http`/`https` with a host; no credentials, query or fragment; returns the URL without trailing slash | none | `JellyfinConfigError::Entry(index, reason)` with fixed reason strings |

### `JellyfinConfigError`

`enum` (`thiserror::Error`, `Debug, Clone, PartialEq, Eq`):

| Variant | Message |
| --- | --- |
| `Entry(usize, &'static str)` | `media.jellyfin entry #{0}: {1}` |
| `Duplicate(usize)` | `media.jellyfin entry #{0}: duplicate base_url` |
| `PartialSingleServer` | `MEDIA__JELLYFIN_BASE_URL and MEDIA__JELLYFIN_API_KEY must be set together` |

### `MediaArgs`

`struct`, `Debug, Clone, Deserialize`, `#[serde(default)]`. Fields:

| Field | Type | Default | Meaning |
| --- | --- | --- | --- |
| `ytdlp_bin` | `String` | `"yt-dlp"` | Pinned yt-dlp binary path |
| `ytdlp_max_concurrent` | `u32` | `2` | Extract concurrency (at least 1 applied later) |
| `ytdlp_timeout_ms` | `u64` | `30_000` | Per-extract budget (range checked by the root crate) |
| `egress_listen` | `String` | `"127.0.0.1:0"` | Loopback address of the in-process egress; non-loopback refused at startup |
| `http_proxy` | `Option<String>` | `None` | Upstream proxy the egress forwards to |
| `https_proxy` | `Option<String>` | `None` | Upstream proxy for 443, falling back to `http_proxy` |
| `no_proxy` | `Option<String>` | `None` | Comma-separated direct-connect hosts |
| `proxy_allow_private_hosts` | `Vec<String>` | empty | SSRF exemptions |
| `jellyfin` | `Vec<JellyfinServer>` | empty | `[[media.jellyfin]]` list |
| `jellyfin_base_url` | `Option<String>` | `None` | Single-server form |
| `jellyfin_api_key` | `Option<JellyfinApiKey>` | `None` | Single-server form |
| `sponsorblock_base_url` | `Option<String>` | public API | Empty value turns the fetch off |

Environment names follow the `MEDIA__` prefix convention (documented in the
module header): `MEDIA__YTDLP_BIN`, `MEDIA__EGRESS_LISTEN`,
`MEDIA__HTTP_PROXY`, `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS`, etc. The root crate
merges flag/env/`.env`/TOML layers and flattens this struct into `ServeArgs`.

### `MediaArgs` methods

| Method | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `Default::default` | `() -> Self` | The defaults in the table above | none | none |
| `jellyfin_servers` | `(&self) -> Result<Vec<JellyfinServer>, JellyfinConfigError>` | Append the single-server env pair to the list (both or neither), validate each entry, reject duplicate base URLs | none | `PartialSingleServer`, `Entry`, `Duplicate` |
| `proxy_allow_private_hosts_normalized` | `(&self) -> Vec<String>` | Trim/drop empty entries, then merge the hosts of configured Jellyfin servers (a configured server is trusted). A malformed Jellyfin list adds nothing (startup validation rejects it) | none | none (Jellyfin parse errors swallowed via `unwrap_or_default`) |
| `egress_config` | `(&self) -> Result<EgressConfig, EgressConfigError>` | Build `bakawatch_egress::config::EgressConfig` from listen address, both proxies, no-proxy list, and the normalized allowlist | none | `EgressConfigError` from the egress crate (`ListenNotLoopback`, `InvalidUpstream`, `UnsupportedUpstreamScheme`, `AllowList`) |
| `ytdlp_config` | `(&self, valkey_url: Option<String>) -> YtDlpConfig` | Fill the engine config: ffmpeg is the `ffmpeg` sibling of `ytdlp_bin` when it has a directory, else bare `ffmpeg`; `max_concurrent.max(1)`; both timeout forms; `proxy_url = bakawatch_egress::endpoint::proxy_url()`; `no_proxy` always empty (the egress applies it); empty Valkey URL counts as unset | Reads the process-global egress endpoint (no I/O) | none |

The `no_proxy: Vec::new()` in `ytdlp_config` is deliberate: yt-dlp must not
bypass the guard with a direct connection; `MEDIA__NO_PROXY` is applied by the
egress.

```mermaid
graph LR
  args["MediaArgs"]
  econf["EgressConfig"]
  yconf["YtDlpConfig"]
  jf["JellyfinServer list"]
  args -->|egress_config| econf
  args -->|ytdlp_config| yconf
  args -->|jellyfin_servers| jf
```
