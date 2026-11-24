//! Media-owned settings, as one clap group (`MediaArgs`).
//!
//! Precedence is flag > env > default. The root crate flattens this group
//! into `ServeArgs`; [`MediaArgs::ytdlp_config`] fills the engine
//! [`YtDlpConfig`] from it.

use clap::Args;

use crate::ytdlp::YtDlpConfig;

/// yt-dlp binary/timeouts, egress proxy, and the SSRF allowlist.
#[derive(Debug, Clone, Args)]
pub struct MediaArgs {
    #[arg(long, env = "YTDLP_BIN", default_value = "yt-dlp")]
    pub ytdlp_bin: String,

    #[arg(long, env = "YTDLP_MAX_CONCURRENT", default_value = "2",
        value_parser = clap::value_parser!(u32).range(1..))]
    pub ytdlp_max_concurrent: u32,

    #[arg(long, env = "YTDLP_TIMEOUT_MS", default_value = "30000",
        value_parser = clap::value_parser!(u64).range(1000..=120000))]
    pub ytdlp_timeout_ms: u64,

    /// Egress proxy for media fetches; also passed to yt-dlp. Never OIDC.
    /// Uppercase only; reqwest's `Proxy::from_environment` already honors
    /// the lowercase spellings at the HTTP client layer.
    #[arg(long, env = "HTTP_PROXY")]
    pub http_proxy: Option<String>,

    #[arg(long, env = "HTTPS_PROXY")]
    pub https_proxy: Option<String>,

    #[arg(long, env = "NO_PROXY")]
    pub no_proxy: Option<String>,

    /// Private hosts exempt from the SSRF block (comma-separated).
    #[arg(long, env = "PROXY_ALLOW_PRIVATE_HOSTS", value_delimiter = ',')]
    pub proxy_allow_private_hosts: Vec<String>,
}

impl MediaArgs {
    /// Trim whitespace and drop empty entries of the allowlist. This is a
    /// real rule for the list's element type: clap splits on commas but
    /// keeps the raw entries.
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
    /// The ffmpeg binary is the `ffmpeg` sibling of `YTDLP_BIN` when that has
    /// a directory, else plain `ffmpeg` (PATH lookup). The proxy is
    /// `HTTPS_PROXY` first, else `HTTP_PROXY`; empty values count as unset.
    /// `valkey_url` comes from the store args (the crate `cache-redis`
    /// backend); empty counts as unset.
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
