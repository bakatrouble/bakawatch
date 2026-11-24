//! Realtime-owned settings: the clap group ([`RealtimeArgs`]) and the WS
//! engine config ([`WsConfig`]) the realtime engine and the socket
//! transport read.
//!
//! The engine and the socket never read the environment: the root crate
//! parses [`RealtimeArgs`] and `bakawatch-api` fills [`WsConfig`] through
//! `ws_config`. Tests use [`WsConfig::test_config`], which pins the engine
//! defaults.

use bakawatch_media::ytdlp::YtDlpConfig;
use clap::Args;

/// Room limits and the YouTube defaults the engine applies.
#[derive(Debug, Clone, Args)]
pub struct RealtimeArgs {
    /// Temporary-room sweep interval in seconds: how often the
    /// server deletes random-slug rooms empty for 24 h. Default 600 (10 min).
    #[arg(long, env = "TEMP_ROOM_SWEEP_INTERVAL_SECS", default_value = "600",
        value_parser = clap::value_parser!(u64).range(60..=86400))]
    pub temp_room_sweep_interval_secs: u64,

    #[arg(long, env = "YOUTUBE_CAPTION_ENRICH", default_value = "false", default_missing_value = "true", num_args = 0..=1)]
    pub youtube_caption_enrich: bool,

    /// Global default for YouTube IFrame playback: when true,
    /// rooms play YouTube items through the official IFrame Player API
    /// instead of the proxy/HLS path. A per-room `youtubeIframe` override
    /// (owner-set over WS) wins when present; the effective value rides in
    /// `room:snapshot`.
    #[arg(long, env = "YOUTUBE_IFRAME_DEFAULT", default_value = "false", default_missing_value = "true", num_args = 0..=1)]
    pub youtube_iframe_default: bool,

    #[arg(long, env = "ROOM_PARTICIPANTS_LIMIT", default_value = "100",
        value_parser = clap::value_parser!(u32).range(1..=100))]
    pub room_participants_limit: u32,

    #[arg(long, env = "ROOM_PLAYLIST_LIMIT", default_value = "50",
        value_parser = clap::value_parser!(u32).range(1..=200))]
    pub room_playlist_limit: u32,

    #[arg(long, env = "ROOM_ACTION_LOG_LIMIT", default_value = "500",
        value_parser = clap::value_parser!(u32).range(1..=1000))]
    pub room_action_log_limit: u32,

    #[arg(long, env = "PLAYLIST_IMPORT_MAX_ITEMS", default_value = "50")]
    pub playlist_import_max_items: u32,
}

/// Settings the WS engine reads. Field-for-field the subset of the serve
/// settings the realtime engine and socket transport touch; every other
/// setting (ports, OIDC, logging, session cookies) stays API-only.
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
