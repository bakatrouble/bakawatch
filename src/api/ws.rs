//! WebSocket transport for `GET /api/ws` (SYNC-207 step 6: `bakasync-ws`).
//!
//! The socket transport — upgrade route, per-socket loop, room registry,
//! Valkey-backed [`RoomBackend`], and the typed wire schema — lives in the
//! `bakasync-ws` crate. This module re-exports it so the existing
//! `crate::api::ws::*` paths (REST handlers, `main.rs`, and the integration
//! tests) keep working unchanged.
//!
//! The engine reads a ws-owned [`WsConfig`], never the serve config: the
//! monolith fills it from [`ServeConfig`](crate::config::ServeConfig) with
//! [`ws_config_from_serve`].

pub use bakasync_ws::WsConfig;
pub use bakasync_ws::ws::*;

/// Fill the engine [`WsConfig`] from the already-parsed serve config.
/// The crate must not import the config layer, so every `ServeConfig`
/// field the engine reads is copied here (plus the media
/// [`YtDlpConfig`](bakasync_media::ytdlp::YtDlpConfig), filled with the same
/// rule the old `ytdlp_config_from_serve` helper used).
pub fn ws_config_from_serve(cfg: &crate::config::ServeConfig) -> WsConfig {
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
