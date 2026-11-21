//! Media re-exports (SYNC-206 step 5: `bakasync-media` crate).
//!
//! The remote/local media pipeline — resolve, proxy, thumbnails, duration,
//! local-file relay, and the yt-dlp wrapper — lives in the `bakasync-media`
//! crate, which depends on `bakasync-domain` and `bakasync-store` only.
//! This module re-exports it so the existing `crate::media::*` paths
//! (realtime, API handlers, `main.rs`, and the in-process `KevyStore`
//! backend) keep working unchanged.
//!
//! The seams the crate needs from the monolith live here too:
//! [`ytdlp_config_from_serve`] fills the media-owned [`YtDlpConfig`] from
//! the serve config (the crate must not import the config layer).
//!
//! Kevy-backed unit tests that need a script-capable fake live in
//! `tests/ytdlp_backend.rs` against the monolith `KevyStore`, which
//! implements the media traits; the media crate keeps only its pure tests.

pub use bakasync_media::{duration, local, proxy, resolve, thumbnail, upstream, url_safety, ytdlp};

/// Fill the media-owned [`ytdlp::YtDlpConfig`] from the already-parsed serve
/// config (uppercase `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY`; the ffmpeg
/// default is the `ffmpeg` sibling of `YTDLP_BIN` when that has a
/// directory, else plain `ffmpeg` on `PATH`). No second env lookup happens
/// here.
pub fn ytdlp_config_from_serve(cfg: &crate::config::ServeConfig) -> ytdlp::YtDlpConfig {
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
    ytdlp::YtDlpConfig {
        ytdlp_bin,
        ffmpeg_bin,
        max_concurrent: cfg.ytdlp_max_concurrent.max(1) as usize,
        timeout: std::time::Duration::from_millis(cfg.ytdlp_timeout_ms),
        timeout_ms: cfg.ytdlp_timeout_ms,
        proxy_url,
        no_proxy,
        valkey_url: cfg.valkey_url.clone().filter(|s| !s.trim().is_empty()),
    }
}
