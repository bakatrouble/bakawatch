//! Media-owned settings ([`MediaArgs`]).
//!
//! Precedence, highest first: command-line flag, environment variable,
//! `.env` file, TOML file, the defaults in [`MediaArgs::default`]. The root
//! crate merges the layers (`src/config/loader.rs`) and flattens this struct
//! into `ServeArgs`; [`MediaArgs::ytdlp_config`] fills the engine
//! [`YtDlpConfig`] from it.
//!
//! Environment names are the `[media]` TOML keys in upper case under the
//! `MEDIA__` prefix: `MEDIA__YTDLP_BIN`, `MEDIA__EGRESS_LISTEN`,
//! `MEDIA__HTTP_PROXY`, `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS`, and so on. In a
//! TOML file they are `[media] ytdlp_bin`, `egress_listen`, `http_proxy`,
//! `proxy_allow_private_hosts`, and so on.

use serde::Deserialize;

use bakawatch_egress::config::{ConfigError as EgressConfigError, DEFAULT_LISTEN, EgressConfig};

use crate::ytdlp::YtDlpConfig;

/// yt-dlp binary/timeouts, the egress proxy settings, and the SSRF allowlist.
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

    /// Loopback address the in-process egress CONNECT proxy binds
    /// (`MEDIA__EGRESS_LISTEN`, default `127.0.0.1:0`). A non-loopback
    /// address is refused at startup.
    pub egress_listen: String,

    /// Upstream proxy the egress forwards its CONNECT tunnels to
    /// (`MEDIA__HTTP_PROXY`). It no longer reaches the HTTP clients directly.
    pub http_proxy: Option<String>,

    /// Upstream proxy for HTTPS (443) egress tunnels
    /// (`MEDIA__HTTPS_PROXY`), falling back to `http_proxy`.
    pub https_proxy: Option<String>,

    /// Hosts the egress connects to directly, bypassing the upstream
    /// (`MEDIA__NO_PROXY`, comma-separated).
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
            egress_listen: DEFAULT_LISTEN.to_owned(),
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

    /// Build the egress settings the binary validates and starts: bind
    /// address, upstream proxies, direct list, and the guard allowlist.
    ///
    /// # Errors
    ///
    /// A non-loopback `MEDIA__EGRESS_LISTEN`, a malformed upstream proxy
    /// URL, or a malformed allowlist entry.
    pub fn egress_config(&self) -> Result<EgressConfig, EgressConfigError> {
        EgressConfig::new(
            &self.egress_listen,
            self.http_proxy.as_deref(),
            self.https_proxy.as_deref(),
            self.no_proxy.as_deref(),
            &self.proxy_allow_private_hosts_normalized(),
        )
    }

    /// Fill the media [`YtDlpConfig`] from these settings.
    ///
    /// The ffmpeg binary is the `ffmpeg` sibling of `MEDIA__YTDLP_BIN` when
    /// that has a directory, else plain `ffmpeg` (PATH lookup). yt-dlp talks
    /// to the in-process egress proxy (`bakawatch_egress::endpoint`), which
    /// forwards to `MEDIA__HTTP_PROXY`/`MEDIA__HTTPS_PROXY` when set; the
    /// direct-connect list is applied by the egress, so yt-dlp's own
    /// `no_proxy` stays empty. `valkey_url` comes from the store args (the
    /// crate `cache-redis` backend); empty counts as unset.
    #[must_use]
    pub fn ytdlp_config(&self, valkey_url: Option<String>) -> YtDlpConfig {
        use std::path::PathBuf;

        let ytdlp_bin = PathBuf::from(self.ytdlp_bin.clone());
        let ffmpeg_bin = ytdlp_bin
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("ffmpeg"), |p| p.join("ffmpeg"));
        YtDlpConfig {
            ytdlp_bin,
            ffmpeg_bin,
            max_concurrent: self.ytdlp_max_concurrent.max(1) as usize,
            timeout: std::time::Duration::from_millis(self.ytdlp_timeout_ms),
            timeout_ms: self.ytdlp_timeout_ms,
            proxy_url: bakawatch_egress::endpoint::proxy_url(),
            no_proxy: Vec::new(),
            valkey_url: valkey_url.filter(|s| !s.trim().is_empty()),
        }
    }
}
