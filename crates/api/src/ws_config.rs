//! `ServeConfig` → engine [`WsConfig`](bakasync_ws::WsConfig) seam.
//!
//! Moved from the monolith `src/api/ws.rs` (SYNC-207 step 6) with step 7:
//! the config layer now lives in this crate, so the filler moves with it.
//! The ws crate never imports the config layer; the monolith fills the
//! ws-owned config here and hands it to the engine.

use bakasync_ws::WsConfig;

use crate::config::ServeConfig;

/// Fill the engine [`WsConfig`] from the already-parsed serve config.
/// Every `ServeConfig` field the engine reads is copied here (plus the media
/// [`YtDlpConfig`](bakasync_media::ytdlp::YtDlpConfig), filled with the same
/// rule the old `ytdlp_config_from_serve` helper used).
pub fn ws_config_from_serve(cfg: &ServeConfig) -> WsConfig {
    use std::path::PathBuf;

    let ytdlp_bin = PathBuf::from(cfg.ytdlp_bin.clone());
    let ffmpeg_bin = ytdlp_bin
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("ffmpeg"))
        .unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let proxy_url = cfg
        .https_proxy
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cfg.http_proxy.clone().filter(|s| !s.trim().is_empty()));
    let no_proxy = cfg
        .no_proxy
        .as_deref()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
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
        ytdlp: bakasync_media::ytdlp::YtDlpConfig {
            ytdlp_bin,
            ffmpeg_bin,
            max_concurrent: cfg.ytdlp_max_concurrent.max(1) as usize,
            timeout: std::time::Duration::from_millis(cfg.ytdlp_timeout_ms),
            timeout_ms: cfg.ytdlp_timeout_ms,
            proxy_url,
            no_proxy,
            valkey_url: cfg.valkey_url.clone().filter(|s| !s.trim().is_empty()),
        },
    }
}
