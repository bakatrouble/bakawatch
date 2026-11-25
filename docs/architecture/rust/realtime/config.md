# config — engine settings

File: `crates/realtime/src/config.rs` (139 lines).

Purpose: the clap/TOML group the root crate fills (`RealtimeArgs`) and the
field subset the engine and the socket transport read (`WsConfig`). The crate
never reads the environment; environment names are `REALTIME__<KEY>` for the
`[realtime]` TOML table.

Depends on: `bakawatch_media::config::JellyfinServer`,
`bakawatch_media::ytdlp::YtDlpConfig`, `serde::Deserialize`.

Owns: no runtime state. Both types are plain config value objects.

## `RealtimeArgs`

`#[derive(Debug, Clone, Deserialize)]`, `#[serde(default)]`, and a manual
`Default` impl that matches the documented defaults.

| Field | Type | Default | Meaning |
| --- | --- | --- | --- |
| `temp_room_sweep_interval_secs` | `u64` | 600 | Sweep interval for temporary (random-slug) rooms empty for 24 h. Range 60..=86400 checked by the root crate. |
| `youtube_caption_enrich` | `bool` | false | Enrich YouTube captions via yt-dlp. |
| `youtube_iframe_default` | `bool` | false | Global default for YouTube IFrame playback; a per-room `youtubeIframe` override wins. |
| `room_participants_limit` | `u32` | 100 | Participants per room cap (1..=100, validated by the root crate). |
| `room_playlist_limit` | `u32` | 50 | Playlist items per room cap (1..=200). |
| `room_action_log_limit` | `u32` | 500 | Action-log cap (1..=1000). |
| `playlist_import_max_items` | `u32` | 50 | Max entries enumerated per import preview. |
| `resolve_queue_delay_ms` | `u64` | 5000 | Minimum gap between the starts of two lazy playlist resolves, process-wide (0..=60000; 0 disables pacing). |

Notes:
- `Default` is hand-written (`impl Default for RealtimeArgs`), so serde
  defaults and the documented defaults stay identical.
- The crate does not enforce the ranges itself; the doc comments say the root
  crate's validation does.

## `WsConfig`

`#[derive(Debug, Clone)]`. Field-for-field the subset of serve settings the
engine and socket transport touch.

| Field | Type | Source setting | Meaning |
| --- | --- | --- | --- |
| `allow_anonymous` | `bool` | `AUTH__ALLOW_ANONYMOUS` | Anonymous callers may create random-slug rooms. |
| `youtube_iframe_default` | `bool` | `REALTIME__YOUTUBE_IFRAME_DEFAULT` | Global IFrame default. |
| `room_playlist_limit` | `u32` | `REALTIME__ROOM_PLAYLIST_LIMIT` | Playlist cap used by reducers. |
| `room_action_log_limit` | `u32` | `REALTIME__ROOM_ACTION_LOG_LIMIT` | Action-log cap used by reducers. |
| `playlist_import_max_items` | `u32` | `REALTIME__PLAYLIST_IMPORT_MAX_ITEMS` | Preview entry cap. |
| `resolve_queue_delay_ms` | `u64` | `REALTIME__RESOLVE_QUEUE_DELAY_MS` | Resolve queue pacing. |
| `ytdlp_timeout_ms` | `u64` | `MEDIA__YTDLP_TIMEOUT_MS` | Per-extract wall clock; also derives the resolve-lease TTL and reclaim interval. |
| `proxy_allow_private_hosts` | `Vec<String>` | `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS` | SSRF exemptions for the media gate. |
| `jellyfin` | `Vec<JellyfinServer>` | `[media] jellyfin` | Configured Jellyfin servers the resolver may fetch from. |
| `sponsorblock_base_url` | `Option<String>` | `MEDIA__SPONSORBLOCK_BASE_URL` | SponsorBlock API base; `None` leaves items without segments. |
| `ytdlp` | `YtDlpConfig` | media settings | yt-dlp/ffmpeg binaries, concurrency, timeout, proxy, Valkey URL. |

Methods:

| Item | Signature | Purpose |
| --- | --- | --- |
| `WsConfig::test_config` | `fn test_config() -> Self` | Test default: anonymous creation allowed, `resolve_queue_delay_ms` 5000, `ytdlp_timeout_ms` 30_000, empty allow list and Jellyfin list, no SponsorBlock base, yt-dlp config with `redis://127.0.0.1:6379` so validation would pass. |

Side effects: none (pure constructors). Errors: none.

Consumers: `room::lifecycle::admission::decide` (`allow_anonymous`),
`playlist::cmd` limits, `resolve::live` (`sponsorblock_base_url`,
`proxy_allow_private_hosts`, `ytdlp`), `hub::RoomHub::with_serve_config`,
`stale_refresh`, and the REST playlist pipeline.
