//! `ServeConfig` → engine [`WsConfig`](bakasync_realtime::config::WsConfig) seam.
//!
//! The ws crate never imports the config layer; this filler reads the
//! ws-owned config here and hands it to the engine.

use bakasync_realtime::config::WsConfig;

use bakasync_config::ServeConfig;

/// Fill the engine [`WsConfig`] from the already-parsed serve config.
/// Every `ServeConfig` field the engine reads is copied here (plus the media
/// [`YtDlpConfig`](bakasync_media::ytdlp::YtDlpConfig), built by
/// `bakasync_config::backends::ytdlp_config_from_serve`).
#[must_use]
pub fn ws_config_from_serve(cfg: &ServeConfig) -> WsConfig {
    WsConfig {
        allow_anonymous: cfg.allow_anonymous,
        youtube_iframe_default: cfg.youtube_iframe_default,
        room_playlist_limit: cfg.room_playlist_limit,
        room_action_log_limit: cfg.room_action_log_limit,
        playlist_import_max_items: cfg.playlist_import_max_items,
        ytdlp_timeout_ms: cfg.ytdlp_timeout_ms,
        proxy_allow_private_hosts: cfg
            .proxy_allow_private_hosts
            .iter()
            .map(|h| h.trim().to_owned())
            .filter(|h| !h.is_empty())
            .collect(),
        ytdlp: bakasync_config::backends::ytdlp_config_from_serve(cfg),
    }
}
