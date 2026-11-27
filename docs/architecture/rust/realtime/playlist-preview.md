# rooms/playlist/preview — URL preview and enumeration

Files: `crates/realtime/src/playlist/preview.rs` (386 lines),
`crates/realtime/src/playlist/preview_jellyfin.rs` (86 lines).

Purpose: `playlist:preview {url}` (owner/moderator; gate and the per-user
bucket run in the router). The URL is SSRF-validated, entries are enumerated in
flat mode through yt-dlp, or through the Jellyfin API for a configured series
or season link; the list is capped at `playlist_import_max_items`; each entry is
flagged duplicate/unavailable; the record is stored under
`playlist:preview:{previewId}` (TTL 900 s) bound to room and caller. The reply
is `playlist:preview:result`.

Depends on: `bakawatch_egress::guard` (SSRF), `bakawatch_media::resolve::jellyfin`
(`classify`, `is_collection`, `collection_entries`, `normalize_pasted`),
`bakawatch_media::ytdlp::YtDlp`, `bakawatch_media::proxy::mint::mint_or_reuse`,
`bakawatch_store::Store` (`preview_put_indexed`) and
`bakawatch_store::repos::tokens`, `bakawatch_schema::shared`,
`crate::dispatch::router` (`error_event`, `error_event_with_reason`),
`crate::playlist::cmd::{RESOLVE_FAILED_CODE, SSRF_BLOCKED_CODE}`.

---

## rooms/playlist/preview.rs

### Constants

| Item | Value |
| --- | --- |
| `PREVIEW_TIMEOUT_CODE` | `"preview_timeout"` |
| `NOT_A_PLAYLIST_CODE` | `"not_a_playlist"` |

### Types

| Item | Shape | Notes |
| --- | --- | --- |
| `RawEntry` | `struct { url: String, title: String, duration_secs: Option<f64>, unavailable: Option<String>, thumbnail_source: Option<String> }` | One enumerated entry. `thumbnail_source` is the keyed Jellyfin URL, never stored on the preview entry. `From<&yt_dlp::model::playlist::PlaylistEntry>`: title falls back to the id; unavailable reason from `availability` or `"unavailable"`. |
| `PreviewEntry` | `struct { entry_id, index, url, title, duration_secs: Option<f64>, is_live: bool, duplicate: bool, unavailable: Option<String>, thumbnail_url: Option<String> }`, `Serialize/Deserialize` | Stored entry; `url` stays server-side for the import re-check. `view() -> PreviewEntryView` drops `url` and maps fields to the wire (`durationSeconds`, `isLive`, `duplicate`, `thumbnailUrl?`). |
| `PreviewRecord` | `struct { preview_id, room_id, caller_id, entries, truncated: bool, total_count: usize }`, `Serialize/Deserialize` | Stored record. `total_count` defaults to 0 for old records. |
| `PreviewError` | `enum { InvalidPayload, Ssrf(String), Timeout, FetchFailed(String), NotAPlaylist }` | `code()`: `invalid_payload`, `ssrf_blocked`, `preview_timeout`, `resolve_failed`, `not_a_playlist`. `event()`: SSRF/fetch carry the reason, timeout carries `"playlist enumeration timed out"`, others plain. |

### Functions

| Item | Signature | Behaviour |
| --- | --- | --- |
| `RawEntry::from` | `impl From<&yt_dlp::model::playlist::PlaylistEntry> for RawEntry` | Mapping described above. |
| `PreviewEntry::view` | `fn view(&self) -> PreviewEntryView` | Wire projection. |
| `PreviewError::code`, `PreviewError::event` | | Error mapping. |
| `normalize_preview_input` | `fn normalize_preview_input(url_raw: &str, servers: &[JellyfinServer]) -> Result<String, PreviewError>` | Trim, then `normalize_pasted`: a configured Jellyfin link becomes its key-free item page link. A keyed link in an unsupported shape → `InvalidPayload`. |
| `canonical_existing` | `fn canonical_existing(urls: Vec<String>, servers: &[JellyfinServer]) -> Vec<String>` | Room URLs in canonical form for the duplicate check; a failed normalization keeps the original. |
| `canonical_video_url` | `fn canonical_video_url(url: &str) -> String` | Trim only; video ids are case-sensitive. |
| `build_preview_entries` | `fn build_preview_entries(raw: &[RawEntry], existing_urls: &[String], cap: usize) -> (Vec<PreviewEntry>, bool)` | Takes `cap` entries; `truncated = raw.len() > cap`; duplicate flag against room URLs and earlier preview entries (first occurrence wins); ids `entry-{index}`; `is_live` always false (flat entries carry no live flag); `thumbnail_url` initially `None`. |
| `new_preview_id` | `fn new_preview_id() -> String` | 16 random bytes, base64url no-pad (22 chars). |
| `validate_preview_url` | `fn validate_preview_url(url_raw: &str, dns: &dyn DnsLookup, allow: &AllowList) -> Result<Url, PreviewError>` | Empty → `InvalidPayload`; SSRF gate with DNS re-resolution; `InvalidUrl`/`UnsupportedScheme` → `InvalidPayload`, other safety errors → `Ssrf(reason)`. |
| `fetch_flat_entries` | `async fn fetch_flat_entries(ytdlp: &YtDlp, url: &str) -> Result<Vec<RawEntry>, YtDlpError>` | `ytdlp.fetch_playlist` (crate runs yt-dlp with `--flat-playlist`), maps entries. |
| `fetch_error_event` | `fn fetch_error_event(&YtDlpError) -> ServerMessage` | `Timeout` → timeout code, else `resolve_failed` with the message. |
| `preview_result_event` | `fn preview_result_event(&PreviewRecord) -> ServerMessage` | `playlist:preview:result` with preview id, `truncated`, `totalCount`, entry views. |
| `save_preview` | `async fn save_preview(store: &Store, record: &PreviewRecord) -> Result<(), String>` | Serializes, then `store.live.preview_put_indexed(preview_id, room_id, json, PLAYLIST_PREVIEW_TTL_SECS)` — one Lua step that also indexes under `playlist:room:{room}:previews`, so room deletion never SCANs. Errors are message strings. |
| `load_import_preview` (in `rooms/playlist/rest/persist.rs`, not this file) | `pub async fn load_import_preview(store: &Store, preview_id: &str, room_id: &str, caller_id: &str) -> Result<PreviewRecord, PlaylistRestError>` | REST import read: `store.live.preview_json` (raw record). `PreviewNotFound` when absent; `Internal` on a store or parse failure; then `authorize_import`. |
| `authorize_import` (in `rooms/playlist/import.rs`, not this file) | `pub fn authorize_import(record: &PreviewRecord, room_id: &str, caller_id: &str) -> Result<(), Value>` | Room and caller binding. `Err` is the `unauthorized` event. |

---

## rooms/playlist/preview_jellyfin.rs

| Item | Signature | Behaviour |
| --- | --- | --- |
| `names_collection` | `async fn names_collection(raw: &str, servers: &[JellyfinServer]) -> bool` | Configured Jellyfin link whose target is a Series or Season. A failed lookup answers `false` (the add proceeds; the resolver reports the failure). |
| `collection_raw_entries` | `async fn collection_raw_entries(link: &JellyfinLink<'_>) -> Result<Vec<RawEntry>, PreviewError>` | `jellyfin::collection_entries`; `None` → `NotAPlaylist`; failure → `FetchFailed(message)`. |
| `raw_entry` (private) | `fn raw_entry(CollectionEntry) -> RawEntry` | Field copy, keeps `thumbnail_source`. |
| `mint_thumbnails` | `async fn mint_thumbnails<D: DnsLookup + Sync>(store, dns, allow, room_id, raw: &[RawEntry], entries: &mut [PreviewEntry], now_ms: u64)` | Zips capped entries with their raw sources; mints each Jellyfin thumbnail through `mint_or_reuse` with room context and stores the same-origin proxy URL. A failed mint leaves the entry without a thumbnail (`warn!`), never the keyed URL. |

`mint_thumbnails` assumes `entries` is the capped prefix of `raw` (same order);
the caller (`hub::preview::run_preview`) builds it that way.
