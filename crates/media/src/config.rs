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

use std::collections::HashSet;
use std::fmt;

use serde::Deserialize;
use thiserror::Error;
use url::Url;

use bakawatch_egress::config::{ConfigError as EgressConfigError, DEFAULT_LISTEN, EgressConfig};

use crate::ytdlp::YtDlpConfig;

/// A Jellyfin API key. `Debug` prints a placeholder, so a derived `Debug`
/// on any struct that holds one never shows the key.
#[derive(Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct JellyfinApiKey(String);

impl JellyfinApiKey {
    /// Wrap a key. The text is not trimmed here; validation does that.
    #[must_use]
    pub fn new(key: &str) -> Self {
        Self(key.to_owned())
    }

    /// The key text, for the outgoing `ApiKey` parameter only.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for JellyfinApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// One Jellyfin server the resolver may fetch from (`[[media.jellyfin]]`).
///
/// The key is sent to the server only: it never reaches a browser or a room
/// member.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct JellyfinServer {
    /// Server root, for example `https://jellyfin.example`. An optional path
    /// prefix is kept; a trailing slash is dropped at validation.
    pub base_url: String,
    /// Server API key, sent as the `ApiKey` query parameter.
    pub api_key: JellyfinApiKey,
}

/// A Jellyfin setting that cannot be used. Messages never echo a key.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum JellyfinConfigError {
    /// An entry of the server list is malformed (`#` is its 0-based index).
    #[error("media.jellyfin entry #{0}: {1}")]
    Entry(usize, &'static str),
    /// Two entries name the same base URL.
    #[error("media.jellyfin entry #{0}: duplicate base_url")]
    Duplicate(usize),
    /// Only one of the single-server env keys is set.
    #[error("MEDIA__JELLYFIN_BASE_URL and MEDIA__JELLYFIN_API_KEY must be set together")]
    PartialSingleServer,
}

impl JellyfinServer {
    /// Check the entry and return it with its base URL normalized (no
    /// trailing slash). `index` labels the error.
    fn validated(self, index: usize) -> Result<Self, JellyfinConfigError> {
        let reason = |text: &'static str| JellyfinConfigError::Entry(index, text);
        let api_key = self.api_key.expose().trim();
        if api_key.is_empty() {
            return Err(reason("api_key must not be empty"));
        }
        let url = Url::parse(self.base_url.trim())
            .map_err(|_| reason("base_url must be an absolute http or https URL"))?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return Err(reason("base_url must be an absolute http or https URL"));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(reason("base_url must not carry credentials"));
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(reason("base_url must not carry a query or fragment"));
        }
        Ok(Self {
            base_url: url.as_str().trim_end_matches('/').to_owned(),
            api_key: JellyfinApiKey(api_key.to_owned()),
        })
    }
}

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

    /// Jellyfin servers the resolver may fetch from (`[[media.jellyfin]]` in
    /// TOML, a list of `{ base_url, api_key }`). Validated by
    /// [`Self::jellyfin_servers`].
    pub jellyfin: Vec<JellyfinServer>,

    /// Single-server form: the base URL (`MEDIA__JELLYFIN_BASE_URL`). Needs
    /// `jellyfin_api_key` too; both join the list.
    pub jellyfin_base_url: Option<String>,

    /// Single-server form: the API key (`MEDIA__JELLYFIN_API_KEY`).
    pub jellyfin_api_key: Option<JellyfinApiKey>,

    /// SponsorBlock API base URL (`MEDIA__SPONSORBLOCK_BASE_URL`). Defaults
    /// to the public API ([`DEFAULT_API_BASE_URL`]); an empty value turns the
    /// fetch off, so YouTube items carry no SponsorBlock segments.
    pub sponsorblock_base_url: Option<String>,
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
            jellyfin: Vec::new(),
            jellyfin_base_url: None,
            jellyfin_api_key: None,
            sponsorblock_base_url: Some(crate::sponsorblock::DEFAULT_API_BASE_URL.to_owned()),
        }
    }
}

impl MediaArgs {
    /// The configured Jellyfin servers: the `[[media.jellyfin]]` list plus
    /// the single-server env form, each validated and base-normalized. A
    /// duplicate base URL is an error.
    ///
    /// # Errors
    ///
    /// A malformed entry, a duplicate base URL, or one half of the
    /// single-server pair without the other.
    pub fn jellyfin_servers(&self) -> Result<Vec<JellyfinServer>, JellyfinConfigError> {
        let mut raw = self.jellyfin.clone();
        let base = self
            .jellyfin_base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let key = self
            .jellyfin_api_key
            .as_ref()
            .map(JellyfinApiKey::expose)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match (base, key) {
            (None, None) => {}
            (Some(base_url), Some(key)) => raw.push(JellyfinServer {
                base_url: base_url.to_owned(),
                api_key: JellyfinApiKey(key.to_owned()),
            }),
            _ => return Err(JellyfinConfigError::PartialSingleServer),
        }
        let mut seen = HashSet::new();
        let mut servers = Vec::with_capacity(raw.len());
        for (index, entry) in raw.into_iter().enumerate() {
            let server = entry.validated(index)?;
            if !seen.insert(server.base_url.clone()) {
                return Err(JellyfinConfigError::Duplicate(index));
            }
            servers.push(server);
        }
        Ok(servers)
    }

    /// Trim whitespace and drop empty entries of the allowlist. This is a
    /// real rule for the list's element type: a comma-separated env value
    /// keeps raw entries, and a flag override or TOML list may carry them
    /// too. The hosts of the configured Jellyfin servers are merged in: a
    /// configured Jellyfin host is trusted, so it may sit on a private
    /// address without a separate entry. A malformed Jellyfin list adds
    /// nothing here; startup validation rejects it.
    #[must_use]
    pub fn proxy_allow_private_hosts_normalized(&self) -> Vec<String> {
        let explicit = self
            .proxy_allow_private_hosts
            .iter()
            .map(|h| h.trim().to_owned())
            .filter(|h| !h.is_empty());
        let jellyfin = self
            .jellyfin_servers()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|server| Url::parse(&server.base_url).ok())
            .filter_map(|url| {
                url.host_str()
                    .map(|h| h.trim_matches(['[', ']']).to_owned())
            });
        explicit.chain(jellyfin).collect()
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

#[cfg(test)]
#[path = "config_tests.rs"]
mod config_tests;
