# Jellyfin branch

Files: `crates/media/src/resolve/jellyfin/mod.rs`, `client.rs`, `tracks.rs`,
`collection.rs`, `language.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `mod.rs` | link shapes, `classify`, `normalize_pasted`, `valid_item_id` | `url`, `crate::config::JellyfinServer`, `client`, `collection` |
| `client.rs` | item fetch, master URL builder, session ids, DTOs | `reqwest`, `serde`, `sha2`, `url`, `tracks`, `mod` (`JellyfinLink`, `item_page_url`), `crate::config::JellyfinServer`, `crate::model`, `crate::upstream::upstream_buffered_client`, `bakawatch_schema::shared::PlaybackMode` |
| `tracks.rs` | `MediaStreamDto`, `SourceTracks`, audio/text track construction | `serde`, `client` (`keyed_url`, `video_master_url`), `language::bcp47`, `crate::config::JellyfinServer`, `crate::model` |
| `renditions.rs` | video qualities: the source plus the 720/480/360 ladder, one stream each | `client` (`MAX_STREAMING_BITRATE`, `video_master_url`), `crate::config::JellyfinServer`, `crate::model::ResolveFailure`, `bakawatch_schema::room::MediaStream` |
| `item_chapters.rs` | `Chapters[]` to chapter spans (each ends at the next start, the last at the runtime) | `serde`, `resolve::chapters` (`normalize_chapters`), `bakawatch_schema::room::PlaylistChapter` |
| `collection.rs` | episode listing and preview entries | `serde`, `std::collections::HashMap`, `client` (`ItemDto`, `TICKS_PER_SECOND`, `fetch_item`, `get_json`, `keyed_url`), `mod` (`JellyfinLink`, `item_page_url`, `valid_item_id`), `crate::config::JellyfinServer`, `crate::model::ResolveFailure` |
| `language.rs` | ISO 639 → BCP-47 mapping | `rust_iso639` (`from_code_2b`, `from_code_2t`, `from_code_3`, `LanguageCode`) |

A configured Jellyfin server (see `config::JellyfinServer`) is resolved through
the server API, never through the raw-URL branches. The pasted link on a
configured server becomes the key-free item page link; the master and thumbnail
URLs keep the key and exist only until minted into proxy tokens.

```mermaid
graph TD
  raw["pasted URL"] --> cls["jellyfin::classify"]
  cls -->|"no match"| key{"carries_server_key?"}
  key -->|"yes"| unsup["UnsupportedLink"]
  key -->|"no"| other["other resolve branches"]
  cls -->|"match"| link["JellyfinLink"]
  link --> single["client::resolve_link"]
  link --> coll["collection::collection_entries"]
  single --> item["GET /Items?ids=..."]
  single --> master["Videos|Audio id master.m3u8"]
  single --> tracks["tracks::source_tracks"]
```

## `jellyfin/mod.rs`

| Item | Shape | Purpose |
| --- | --- | --- |
| `LinkKind` | `enum { ItemPage, Download, Stream }` | Which accepted shape matched |
| `JellyfinLink<'a>` | `{ server: &'a JellyfinServer, item_id: String, kind: LinkKind }` | A link on a configured server |
| `UnsupportedLink` | unit struct, `thiserror::Error` | `"unsupported Jellyfin link: paste the item page link instead"` |
| `client` | private module | Item fetch + relay plan |
| `collection` | pub module | Series/season listing |
| `language` | pub module | BCP-47 mapping |
| `tracks` | pub module | Audio/subtitle tracks |

Re-exports: `resolve_link` (from `client`), `CollectionEntry`,
`collection_entries`, `is_collection`.

### Functions

| Function | Signature | Rules | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `classify` | `<'a>(raw: &str, servers: &'a [JellyfinServer]) -> Option<JellyfinLink<'a>>` | Parses `http`/`https`; finds the first server whose origin + base path contains the URL; then `kind_and_id`. `None` for no server or unrecognised shape | none | none |
| `item_page_url` | `(server, item_id) -> String` | `{base_url}/web/#/details?id={item_id}` | none | none |
| `normalize_pasted` | `(raw, servers) -> Result<String, UnsupportedLink>` | Recognised link → key-free item page link. Other configured-server URL with a key → `Err`. Everything else passes through | none | `UnsupportedLink` |
| `carries_server_key` | `(raw, servers) -> bool` | URL is on a configured server (origin + base path) and its query has `ApiKey`/`api_key` any case | none | none |
| `path_under_base` (private) | `(&Url, &JellyfinServer) -> Option<String>` | Scheme, host and effective port must match; strips the base path prefix; the rest must start with `/` | none | none |
| `kind_and_id` (private) | `(&Url, rest: &str) -> Option<(LinkKind, String)>` | Case-insensitive segments: `["web"]` or `["web", ""\|"index.html"]` → `ItemPage` with the id from `#/details?id=`; `["items", _, "download"]` → `Download`; `["videos", _, _, ..]` → `Stream`. The id is `segments[1]` | none | none |
| `fragment_item_id` (private) | `(&Url) -> Option<String>` | Fragment without leading `/`, split at `?`; route must be `details`; form-decoded `id` must be a valid item id | none | none |
| `valid_item_id` | `pub(super) (id) -> Option<String>` | 32 hex digits (any case) with at most 36 chars total, only hex digits and `-` | none | none |

Accepted shapes mean an API key is never forwarded from the pasted URL: the
key always comes from configuration.

## `jellyfin/client.rs`

| Item | Value / Shape | Purpose |
| --- | --- | --- |
| `MAX_STREAMING_BITRATE` | `u64 = 120_000_000` | Video bitrate ceiling on master requests; Jellyfin caps it to its own quality target, and without it the transcode drops to ~240p |
| `TICKS_PER_SECOND` (private) | `i64 = 10_000_000` | Jellyfin `RunTimeTicks` are 100 ns units |
| `ITEM_NOT_FOUND` (private) | `"Jellyfin item not found (it may have been removed)"` | Fixed failure text |
| `ITEM_FIELDS` (private) | `"MediaSources,MediaStreams,Chapters"` | Fields requested so tracks and chapters are present |
| `ItemsPage` (private) | `{ items: Vec<ItemDto> }`, `PascalCase` | `GET /Items?ids=...` answer |
| `ItemDto` | `Type`→`kind`, `name`, `series_id`, `series_name`, `parent_index_number`, `index_number`, `run_time_ticks`, `media_sources`, `chapters: Vec<ChapterDto>`, `image_tags: HashMap<String,String>` | Subset the resolver reads |
| `MediaSourceDto` (private) | `{ id, media_streams: Vec<MediaStreamDto> }` | One `MediaSources` entry |

### `resolve_link`

```rust
pub async fn resolve_link(link: &JellyfinLink<'_>) -> Result<ResolvedMedia, ResolveFailure>
```

1. `fetch_item(server, item_id)`.
2. Item type: `Movie`/`Episode`/`Video` → video; `Audio` → audio;
   `Series`/`Season` → `MetadataFailed("Jellyfin series and season links import
   as a playlist, not a single item")`; anything else →
   `MetadataFailed("unsupported Jellyfin item type: {other}")`.
3. `media_source_id` = first media source's id, else the item id.
4. Video items: `video_master_url(..., default_audio_index(streams), SOURCE)`,
   so the playing audio is the first track the player lists (never Jellyfin's
   own default pick), and one stream per quality from `renditions::video_streams`
   (source height from the video stream's `Height`). Lower qualities add
   `MaxHeight` and a lower `VideoBitRate` with their own `PlaySessionId`; they
   carry the key until the mint step. Audio items: `audio_master_url`.
5. Tracks via `tracks::source_tracks` (empty `SourceTracks::default()` for
   audio items). Styled (ASS/SSA) tracks then get fonts in `fonts.rs`: each
   track's own file is fetched and its `Style` `Fontname`s and `\fn` overrides
   are collected; only the candidates with a matching family (item font
   attachments, then the server's fallback fonts from `FallbackFont/Fonts`) are
   copied into the static font cache (`crates/media/src/fonts.rs`) and listed
   as `/api/fonts/{key}`. Best-effort: a failed fetch drops that font only.
   Fonts are never minted: the cache key is `sha256(upstream URL)`.
6. Thumbnail: keyed `Items/{id}/Images/Primary` when the item has a `Primary`
   image tag, else `None`.
7. Builds `ResolvedMedia`: `source_url` = key-free item page, `playable_url` =
   master URL (with key), title from `display_title`, duration from ticks,
   `PlaybackMode::Relay`, `SourceKind::Direct`, streams (see 4; the source
   stream is `id="default"`, label `"{height}p"` or `"Transcoded"` when the
   height is unknown), `adaptive: true`, tracks, `is_live: false`, chapters from
   `item_chapters` (`Chapters[]` spans, see `item_chapters.rs`), no sponsor
   segments.

Side effects: one `GET` to the Jellyfin server (through the egress buffered
client). Errors: `MetadataFailed` (not found, key rejected, unsupported type,
unexpected body, egress client build) or `SourceUnreachable` (transport,
non-success status). No message carries the key.

### Other functions

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `fetch_item` | `pub(super) async (server, item_id) -> Result<ItemDto, ResolveFailure>` | `get_json("Items", [("ids", id), ("Fields", ITEM_FIELDS)])`, first item; empty → not-found | HTTP GET | as `get_json` |
| `get_json` | `pub(super) async <T: DeserializeOwned>(server, path, pairs) -> Result<T, ResolveFailure>` | Builds the egress buffered client, `keyed_url`, sends GET; maps 404 → not found, 401/403 → "Jellyfin rejected the configured API key", other non-success → "Jellyfin answered HTTP {code}", body parse failure → "unexpected response from Jellyfin" | HTTP GET through the egress | `MetadataFailed`, `SourceUnreachable` |
| `audio_master_url` (private) | `(server, item_id, media_source_id) -> Result<Url, ResolveFailure>` | Audio items: `Audio/{id}/master.m3u8` with `MediaSourceId`, `PlaySessionId`, `AudioCodec=aac`, `SegmentContainer=ts`, `MaxStreamingBitrate`. Video items use `video_master_url` directly | none | URL build failure (`MetadataFailed`) |
| `video_master_url` | `pub(super) (server, item_id, media_source_id, audio_index: Option<i64>, rendition: Rendition) -> Result<Url, ResolveFailure>` | `Videos/{id}/master.m3u8` with `MediaSourceId`, `PlaySessionId`, `VideoCodec=h264`, `AudioCodec=aac`, `SegmentContainer=ts`, `VideoBitRate`, `AudioStreamIndex` when an index is given, and `MaxHeight` for a lower rendition. The session id covers the audio pick, the bitrate and the height cap, because Jellyfin reuses a running transcode job for the same id | none | as above |
| `play_session_id` (private) | `(parts: &[&str]) -> String` | SHA-256 over each part plus a NUL separator, first 16 bytes as 32 lowercase hex chars. Deterministic: a manifest re-fetch reuses the transcode job; a different choice gets a new job (Jellyfin keys the job on the session) | none | none |
| `keyed_url` | `pub(super) (server, path, pairs) -> Result<Url, ResolveFailure>` | `{base}/{path}?{pairs...}&ApiKey={key}`; the key is always the last pair | none | `MetadataFailed("invalid Jellyfin base URL")` |
| `display_title` (private) | `(&ItemDto) -> String` | `Series SxxEyy – Name` for an episode with a non-blank series name and both numbers; else the item name | none | none |
| `unreachable_text` (private) | `(&reqwest::Error) -> String` | Fixed wording: timeout → "the Jellyfin server did not answer in time", else "the Jellyfin server could not be reached". The reqwest text is never used because it can carry the request URL (and thus the key) | none | none |

## `jellyfin/tracks.rs`

| Item | Shape | Purpose |
| --- | --- | --- |
| `MAX_LABEL_CHARS` (private) | `64` | |
| `TEXT_CODECS` (private) | `srt, subrip, ass, ssa, vtt, webvtt` | Text codecs; `served_format` (private) keeps `ass`/`ssa` raw and maps every other one to `vtt` |
| `MediaStreamDto` | `Type`→`kind`, `index`, `language`, `title`, `display_title`, `codec`, `is_default` | One `MediaStreams` entry |
| `SourceTracks` | `{ audio: Vec<AudioTrack>, text: Vec<TextTrack>, unavailable: Vec<String> }` | Lists for one media source |

| Function | Signature | Purpose | Errors |
| --- | --- | --- | --- |
| `source_tracks` | `(server, item_id, source_id, streams) -> Result<SourceTracks, ResolveFailure>` | `audio_tracks` + `text_tracks` | URL build failure |
| `audio_tracks` (private) | same inputs → `Result<Vec<AudioTrack>, _>` | Streams of type `Audio` with an index, default first; each `src = video_master_url(..., Some(index))` with `AudioStreamIndex`, `id = index`, label, BCP-47 language, `is_default = position == 0`, `auto_dubbed: false`, and `streams = video_streams(..., Some(index), video_height)`, the track's own quality ladder (each master carries that index) | URL build |
| `text_tracks` (private) | → `Result<(Vec<TextTrack>, Vec<String>), _>` | Subtitle streams split into text and image codecs. Image labels become `unavailable`. Text tracks: `src` = `Videos/{item}/{source}/Subtitles/{index}/Stream.{format}` (keyed; format `vtt`, `ass` or `ssa`), `id = "{lang}-{position+1}"` (`track` when none), `track_type` = format, `kind Subtitles`, `is_default` only when the stream is flagged default, `needs_mint: true` | URL build |
| `of_kind` (private) | `(streams, kind) -> Vec<&MediaStreamDto>` | Case-insensitive type match, index required | none |
| `default_first` (private) | `(Vec<&MediaStreamDto>) -> Vec<&MediaStreamDto>` | Moves the flagged default to the front (first stream when none is flagged) | none |
| `is_text_codec` (private) | `(Option<&str>) -> bool` | In `TEXT_CODECS` | none |
| `language` (private) | `(&MediaStreamDto) -> Option<String>` | `language::bcp47` | none |
| `label` (private) | `(&MediaStreamDto, fallback) -> String` | Title, else display title, else language, else fallback; 64 chars | none |

Audio switching replaces the source (each track names its own transcoded
master). The alternative of one `EXT-X-MEDIA` rendition per track was not used
because Jellyfin was not verified to serve audio-only renditions for video
items.

## `jellyfin/collection.rs`

Series and season links enumerate episodes for a playlist preview.

| Item | Shape | Purpose |
| --- | --- | --- |
| `VIRTUAL_EPISODE_REASON` | `"missing episode: not on the Jellyfin server"` | Unavailability reason for `LocationType == "Virtual"` |
| `CollectionEntry` | `{ url, title, duration_secs: Option<f64>, unavailable: Option<String>, thumbnail_source: Option<String> }` | One preview entry; `url` is the key-free item page, `thumbnail_source` is the keyed `Images/Primary` URL (minted by the caller, never stored) |
| `EpisodesDto` (private) | `{ items: Vec<EpisodeDto> }` | `GET /Shows/{id}/Episodes` |
| `EpisodeDto` (private) | `id`, `name`, `parent_index_number`, `index_number`, `run_time_ticks`, `location_type`, `image_tags` | One listing entry |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `collection_entries` | `async (link) -> Result<Option<Vec<CollectionEntry>>, ResolveFailure>` | `Ok(None)` when the item is neither `Series` nor `Season`. For `Series` lists every episode; for `Season` passes `SeasonId`. Sorts by `order_key`, filters entries whose id is invalid, maps `entry` | two HTTP GETs | `ResolveFailure` (fixed wording, no key) |
| `is_collection` | `async (link) -> Result<bool, ResolveFailure>` | One item fetch; true for `Series`/`Season`; used by the add path to route to preview | one HTTP GET | as above |
| `series_of` (private) | `(&ItemDto) -> Result<String, ResolveFailure>` | `SeriesId` must be a valid item id, else "Jellyfin season has no valid series" | none | `MetadataFailed` |
| `order_key` (private) | `(is_series: bool, &EpisodeDto) -> (bool, i64, i64)` | For a series only, season 0 (specials) sorts last; then season, then episode; unknown numbers use `i64::MAX` | none | none |
| `entry` (private) | `(&JellyfinServer, &EpisodeDto) -> CollectionEntry` | Builds one entry: item page URL, `SxxEyy – Name` title, whole seconds from ticks (`u32`, then `f64`), virtual-episode reason, keyed thumbnail when a `Primary` tag exists | none | none |
| `episode_title` (private) | `(&EpisodeDto) -> String` | `SxxEyy – Name` when both numbers exist, else the name | none | none |

## `jellyfin/language.rs`

Jellyfin reports `Language` as ISO 639-2 (`eng`, `jpn`, `fre`). The wire wants
BCP-47.

| Item | Signature | Purpose |
| --- | --- | --- |
| `NO_LANGUAGE` (private) | `["und", "mul", "zxx"]` | Codes that name no language |
| `bcp47` | `(raw: &str) -> Option<String>` | Trim + lowercase; empty → `None`; lookup hit: `und/mul/zxx` → `None`, else ISO 639-1 when present, else the 639-2/T code; unknown code passes through lowercased; lookup miss → the lowercased input |
| `lookup` (private) | `(code) -> Option<LanguageCode>` | `rust_iso639` in order: 639-2/B, 639-2/T, 639-3 |

No side effects, no errors.
