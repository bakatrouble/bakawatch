//! WS engine config (SYNC-207 step 6): the subset of the serve config the
//! realtime engine and the socket transport read.
//!
//! The crate must not import the monolith config layer, so the monolith
//! fills this struct from `WsConfig` (`ws_config_from_serve` in
//! `bakasync::api::ws`). Tests use [`WsConfig::test_config`], which pins
//! the same defaults the old `default_serve_config` literal carried.

use bakasync_media::ytdlp::YtDlpConfig;

/// Settings the WS engine reads. Field-for-field the subset of
/// `WsConfig` the moved `realtime` + `api::ws` code touches; every other
/// serve field (ports, OIDC, logging, session cookies) stays monolith-only.
#[derive(Debug, Clone)]
pub struct WsConfig {
    /// `ALLOW_ANONYMOUS`: anonymous callers may create random-slug rooms.
    pub allow_anonymous: bool,
    /// `YOUTUBE_IFRAME_DEFAULT`: global default for YouTube IFrame playback.
    pub youtube_iframe_default: bool,
    /// `ROOM_PLAYLIST_LIMIT`: cap on playlist items per room.
    pub room_playlist_limit: u32,
    /// `ROOM_ACTION_LOG_LIMIT`: cap on the bounded action log.
    pub room_action_log_limit: u32,
    /// `PLAYLIST_IMPORT_MAX_ITEMS`: cap on import entries per request.
    pub playlist_import_max_items: u32,
    /// `YTDLP_TIMEOUT_MS`: per-extract wall-clock budget (also derives the
    /// resolve-lease heartbeat TTL and the reclaim interval).
    pub ytdlp_timeout_ms: u64,
    /// `PROXY_ALLOW_PRIVATE_HOSTS`: SSRF exemptions for the media gate.
    pub proxy_allow_private_hosts: Vec<String>,
    /// Media-pipeline config (yt-dlp binary, proxy, timeouts, Valkey URL),
    /// filled from the same serve fields the old `ytdlp_config_from_serve`
    /// helper read.
    pub ytdlp: YtDlpConfig,
}

impl WsConfig {
    /// Test default: anonymous creation allowed, Valkey URL present (so
    /// validation would pass), matching the old monolith test literal.
    /// Production always overrides this via `ws_config_from_serve`.
    #[must_use]
    pub fn test_config() -> Self {
        Self {
            allow_anonymous: true,
            youtube_iframe_default: false,
            room_playlist_limit: 50,
            room_action_log_limit: 500,
            playlist_import_max_items: 50,
            ytdlp_timeout_ms: 30_000,
            proxy_allow_private_hosts: Vec::new(),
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
