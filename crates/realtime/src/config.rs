//! Realtime-owned settings ([`RealtimeArgs`]) and the WS engine config
//! ([`WsConfig`]) the realtime engine and the socket transport read.
//!
//! The engine and the socket never read the environment: the root crate
//! merges the layers (`src/config/loader.rs`) into [`RealtimeArgs`], and
//! `bakawatch-api` fills [`WsConfig`] through `ws_config`. Tests use
//! [`WsConfig::test_config`], which pins the engine defaults.
//!
//! Environment names are the `[realtime]` TOML keys in upper case under the
//! `REALTIME__` prefix (`REALTIME__ROOM_PLAYLIST_LIMIT`, ...); in a TOML file
//! they are `[realtime] room_playlist_limit`, and so on.

use bakawatch_egress::guard::AllowList;
use bakawatch_media::config::JellyfinServer;
use bakawatch_media::ytdlp::YtDlpConfig;
use serde::Deserialize;

/// Room limits and the YouTube defaults the engine applies.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RealtimeArgs {
    /// Temporary-room sweep interval in seconds: how often the
    /// server deletes random-slug rooms empty for 24 h. Default 600 (10 min),
    /// range 60..=86400, enforced by the root crate's validation.
    pub temp_room_sweep_interval_secs: u64,

    /// Global default for YouTube IFrame playback: when true,
    /// rooms play YouTube items through the official IFrame Player API
    /// instead of the proxy/HLS path. A per-room `youtubeIframe` override
    /// (owner-set over WS) wins when present; the effective value rides in
    /// `room:snapshot`.
    pub youtube_iframe_default: bool,

    /// Cap on participants per room (default 100, range 1..=100, enforced by
    /// the root crate's validation).
    pub room_participants_limit: u32,

    /// Cap on playlist items per room (default 50, range 1..=200, enforced
    /// by the root crate's validation).
    pub room_playlist_limit: u32,

    /// Cap on the room action log (default 500, range 1..=1000, enforced by
    /// the root crate's validation).
    pub room_action_log_limit: u32,

    /// Max playlist-import entries enumerated per preview (default 50).
    pub playlist_import_max_items: u32,

    /// Minimum gap in milliseconds between the starts of two lazy playlist
    /// resolves, across all rooms (default 5000, range 0..=60000, enforced
    /// by the root crate's validation). 0 turns the pacing off.
    pub resolve_queue_delay_ms: u64,
}

impl Default for RealtimeArgs {
    fn default() -> Self {
        Self {
            temp_room_sweep_interval_secs: 600,
            youtube_iframe_default: false,
            room_participants_limit: 100,
            room_playlist_limit: 50,
            room_action_log_limit: 500,
            playlist_import_max_items: 50,
            resolve_queue_delay_ms: 5_000,
        }
    }
}

/// Settings the WS engine reads. Field-for-field the subset of the serve
/// settings the realtime engine and socket transport touch; every other
/// setting (ports, OIDC, logging, session cookies) stays API-only.
#[derive(Debug, Clone)]
pub struct WsConfig {
    /// `AUTH__ALLOW_ANONYMOUS`: anonymous callers may create random-slug
    /// rooms.
    pub allow_anonymous: bool,
    /// `REALTIME__YOUTUBE_IFRAME_DEFAULT`: global default for YouTube IFrame
    /// playback.
    pub youtube_iframe_default: bool,
    /// `REALTIME__ROOM_PLAYLIST_LIMIT`: cap on playlist items per room.
    pub room_playlist_limit: u32,
    /// `REALTIME__ROOM_ACTION_LOG_LIMIT`: cap on the bounded action log.
    pub room_action_log_limit: u32,
    /// `REALTIME__PLAYLIST_IMPORT_MAX_ITEMS`: cap on import entries per
    /// request.
    pub playlist_import_max_items: u32,
    /// `REALTIME__RESOLVE_QUEUE_DELAY_MS`: minimum gap between the starts of
    /// two lazy playlist resolves, process-wide.
    pub resolve_queue_delay_ms: u64,
    /// `MEDIA__YTDLP_TIMEOUT_MS`: per-extract wall-clock budget (also derives
    /// the resolve-lease heartbeat TTL and the reclaim interval).
    pub ytdlp_timeout_ms: u64,
    /// `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS`: SSRF exemptions for the media gate.
    pub proxy_allow_private_hosts: Vec<String>,
    /// `[media] jellyfin`: the configured Jellyfin servers the resolver may
    /// fetch from. Validated at startup.
    pub jellyfin: Vec<JellyfinServer>,
    /// `MEDIA__SPONSORBLOCK_BASE_URL`: SponsorBlock API base for YouTube
    /// items, the public API unless configured empty; `None` leaves items
    /// without segments.
    pub sponsorblock_base_url: Option<String>,
    /// Media-pipeline config (yt-dlp binary, proxy, timeouts, Valkey URL),
    /// filled from the same media settings the API `ws_config` helper reads.
    pub ytdlp: YtDlpConfig,
}

impl WsConfig {
    /// Test default: anonymous creation allowed, Valkey URL present (so
    /// validation would pass). Production always overrides this via
    /// `ws_config`.
    #[must_use]
    pub fn test_config() -> Self {
        Self {
            allow_anonymous: true,
            youtube_iframe_default: false,
            room_playlist_limit: 50,
            room_action_log_limit: 500,
            playlist_import_max_items: 50,
            resolve_queue_delay_ms: 5_000,
            ytdlp_timeout_ms: 30_000,
            proxy_allow_private_hosts: Vec::new(),
            jellyfin: Vec::new(),
            sponsorblock_base_url: None,
            ytdlp: YtDlpConfig {
                ytdlp_bin: std::path::PathBuf::from("yt-dlp"),
                ffmpeg_bin: std::path::PathBuf::from("ffmpeg"),
                max_concurrent: 2,
                timeout: std::time::Duration::from_secs(30),
                timeout_ms: 30_000,
                proxy_url: None,
                no_proxy: Vec::new(),
                valkey_url: Some("redis://127.0.0.1:6379".to_owned()),
            },
        }
    }
}

impl From<&WsConfig> for AllowList {
    fn from(serve: &WsConfig) -> Self {
        AllowList::from_entries(&serve.proxy_allow_private_hosts).unwrap_or_default()
    }
}
