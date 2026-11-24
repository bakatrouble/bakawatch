//! Media-owned settings ([`MediaArgs`]).
//!
//! Precedence, highest first: command-line flag, environment variable,
//! `.env` file, TOML file, the defaults in [`MediaArgs::default`]. The root
//! crate merges the layers (`src/config/loader.rs`) and flattens this struct
//! into `ServeArgs`; [`MediaArgs::ytdlp_config`] fills the engine
//! [`YtDlpConfig`] from it.
//!
//! Environment names are the `[media]` TOML keys in upper case under the
//! `MEDIA__` prefix: `MEDIA__YTDLP_BIN`, `MEDIA__HTTP_PROXY`,
//! `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS`, and so on. In a TOML file they are
//! `[media] ytdlp_bin`, `http_proxy`, `proxy_allow_private_hosts`, and so on.

use serde::Deserialize;

use crate::ytdlp::YtDlpConfig;

/// yt-dlp binary/timeouts, egress proxy, and the SSRF allowlist.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct MediaArgs {
    /// Path to the pinned yt-dlp binary (default `yt-dlp`).
    pub ytdlp_bin: String,

    /// Max concurrent yt-dlp extractions (default 2, at least 1).
    pub ytdlp_max_concurrent: u32,

    /// Per-extract wall-clock budget in ms (default 30000, range
    /// 1000..=120000, enforced by the root crate's validation).
    pub ytdlp_timeout_ms: u64,

    /// Egress proxy for media fetches; also passed to yt-dlp. Never OIDC.
    /// Read from the `MEDIA__HTTP_PROXY` setting only; reqwest's
    /// `Proxy::from_environment` already honors the lowercase spellings at
    /// the HTTP client layer.
    pub http_proxy: Option<String>,

    /// Egress proxy for HTTPS media fetches (`MEDIA__HTTPS_PROXY`).
    pub https_proxy: Option<String>,

    /// Hosts that bypass the egress proxy (`MEDIA__NO_PROXY`,
    /// comma-separated).
    pub no_proxy: Option<String>,

    /// Private hosts exempt from the SSRF block (comma-separated;
    /// `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS`, or a TOML list).
    pub proxy_allow_private_hosts: Vec<String>,
}

impl Default for MediaArgs {
    fn default() -> Self {
        Self {
            ytdlp_bin: "yt-dlp".to_owned(),
            ytdlp_max_concurrent: 2,
            ytdlp_timeout_ms: 30_000,
            http_proxy: None,
            https_proxy: None,
            no_proxy: None,
            proxy_allow_private_hosts: Vec::new(),
        }
    }
}

impl MediaArgs {
    /// Trim whitespace and drop empty entries of the allowlist. This is a
    /// real rule for the list's element type: a comma-separated env value
    /// keeps raw entries, and a flag override or TOML list may carry them
    /// too.
    #[must_use]
    pub fn proxy_allow_private_hosts_normalized(&self) -> Vec<String> {
        self.proxy_allow_private_hosts
            .iter()
            .map(|h| h.trim().to_owned())
            .filter(|h| !h.is_empty())
            .collect()
    }

    /// Fill the media [`YtDlpConfig`] from these settings.
    ///
    /// The ffmpeg binary is the `ffmpeg` sibling of `MEDIA__YTDLP_BIN` when
    /// that has a directory, else plain `ffmpeg` (PATH lookup). The proxy is
    /// `MEDIA__HTTPS_PROXY` first, else `MEDIA__HTTP_PROXY`; empty values
    /// count as unset. `valkey_url` comes from the store args (the crate
    /// `cache-redis` backend); empty counts as unset.
    #[must_use]
    pub fn ytdlp_config(&self, valkey_url: Option<String>) -> YtDlpConfig {
        use std::path::PathBuf;

        let ytdlp_bin = PathBuf::from(self.ytdlp_bin.clone());
        let ffmpeg_bin = ytdlp_bin
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("ffmpeg"), |p| p.join("ffmpeg"));
        let proxy_url = self
            .https_proxy
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.http_proxy.clone().filter(|s| !s.trim().is_empty()));
        let no_proxy = self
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
            max_concurrent: self.ytdlp_max_concurrent.max(1) as usize,
            timeout: std::time::Duration::from_millis(self.ytdlp_timeout_ms),
            timeout_ms: self.ytdlp_timeout_ms,
            proxy_url,
            no_proxy,
            valkey_url: valkey_url.filter(|s| !s.trim().is_empty()),
        }
    }
}
