//! Startup backends: the optional Valkey, SQL and yt-dlp handles, built once
//! from [`ServeConfig`] and shared by the router, the WS engine and the
//! background tasks.

use bakasync_media::ytdlp::{YtDlp, YtDlpConfig};
use bakasync_store::sql::SqlStore;
use bakasync_store::valkey::Store;

use bakasync_config::ServeConfig;

/// Optional backends. `store` is the Valkey handle (probes degrade without
/// it); `meta` is the SQL metadata backend (fail-closed when `store` exists
/// but `meta` is missing); `ytdlp` is the shared media-check handle (the
/// check route stays unmounted without it).
#[derive(Clone)]
pub struct Backends {
    /// Live Valkey handle, if connected.
    pub store: Option<Store>,
    /// SQL metadata backend, if connected.
    pub meta: Option<SqlStore>,
    /// Shared yt-dlp handle, if built.
    pub ytdlp: Option<YtDlp>,
}

impl Backends {
    /// Bundle already-built handles.
    #[must_use]
    pub fn new(store: Option<Store>, meta: Option<SqlStore>, ytdlp: Option<YtDlp>) -> Self {
        Self { store, meta, ytdlp }
    }

    /// Connect the backends the config asks for.
    ///
    /// Best-effort: a Valkey or yt-dlp failure logs a warning and leaves the
    /// handle `None`, so probes report it down and the media-check route stays
    /// unmounted. The metadata database is fail-closed: when Valkey is up, a
    /// failed SQL connect returns an error and the caller must refuse to start.
    ///
    /// # Errors
    ///
    /// Returns the metadata-database failure message.
    pub async fn connect(config: &ServeConfig) -> Result<Self, String> {
        let store = match &config.valkey_url {
            Some(url) => match Store::connect_with_timeout(
                url,
                std::time::Duration::from_millis(config.valkey_op_timeout_ms),
            )
            .await
            {
                Ok(store) => Some(store),
                Err(err) => {
                    tracing::warn!(
                        "valkey unavailable at startup ({err}); probes will report down"
                    );
                    None
                }
            },
            None => None,
        };
        let ytdlp = match YtDlp::build(&ytdlp_config_from_serve(config)).await {
            Ok(handle) => Some(handle),
            Err(err) => {
                tracing::warn!("media check disabled: yt-dlp unavailable ({err})");
                None
            }
        };
        let meta = match &store {
            Some(handle) => {
                match SqlStore::connect(&config.database_url_resolved(), handle.clone()).await {
                    Ok(meta) => Some(meta),
                    Err(err) => return Err(format!("metadata database unavailable: {err}")),
                }
            }
            None => None,
        };
        Ok(Self::new(store, meta, ytdlp))
    }
}

/// Fill the media [`YtDlpConfig`] from the serve config.
///
/// The ffmpeg binary is the `ffmpeg` sibling of `YTDLP_BIN` when that has a
/// directory, else plain `ffmpeg` (PATH lookup). The proxy is `HTTPS_PROXY`
/// first, else `HTTP_PROXY`; empty values count as unset.
#[must_use]
pub fn ytdlp_config_from_serve(cfg: &ServeConfig) -> YtDlpConfig {
    use std::path::PathBuf;

    let ytdlp_bin = PathBuf::from(cfg.ytdlp_bin.clone());
    let ffmpeg_bin = ytdlp_bin
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("ffmpeg"), |p| p.join("ffmpeg"));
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
    YtDlpConfig {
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
