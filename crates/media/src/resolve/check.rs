//! The media check: is this URL playable in a room, and what should the user
//! read about it. The api maps the report to its response schema.

use std::sync::Arc;

use super::cors_probe::{CorsProbe, ProbeTransport};
use super::jellyfin;
use super::{Extractor, ResolveFailure, ResolveInput, resolve_media_source};
use crate::config::JellyfinServer;
use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::DnsLookup;
use bakawatch_schema::shared::PlaybackMode;

/// What a check depends on: the extractor, the CORS probe, DNS, the
/// private-host allow list, and the configured Jellyfin servers.
pub struct CheckDeps<E: Extractor, T: ProbeTransport, D: DnsLookup> {
    /// Resolves the page to its streams.
    pub extractor: E,
    /// Probes the stream host for CORS.
    pub cors: Arc<CorsProbe<T>>,
    /// Resolves and vets host addresses.
    pub dns: D,
    /// Private hosts the operator allowed.
    pub allow: AllowList,
    /// Configured Jellyfin servers (`[media] jellyfin`).
    pub jellyfin: Vec<JellyfinServer>,
}

impl<E, T, D> Clone for CheckDeps<E, T, D>
where
    E: Extractor + Clone,
    T: ProbeTransport,
    D: DnsLookup + Clone,
{
    fn clone(&self) -> Self {
        Self {
            extractor: self.extractor.clone(),
            cors: Arc::clone(&self.cors),
            dns: self.dns.clone(),
            allow: self.allow.clone(),
            jellyfin: self.jellyfin.clone(),
        }
    }
}

/// A playable URL and what it resolved to.
#[derive(Clone, Debug, PartialEq)]
pub struct Playable {
    /// Canonical URL that was checked.
    pub url: String,
    /// Title from the extractor.
    pub title: String,
    /// How the room plays it.
    pub playback_mode: PlaybackMode,
    /// Duration in seconds, when known.
    pub duration_seconds: Option<u64>,
    /// Whether it is a live stream.
    pub is_live: bool,
    /// Whether the provider is played natively (YouTube, Vimeo).
    pub native: bool,
    /// Number of streams the resolver found.
    pub stream_count: usize,
    /// The user-facing sentence for this result.
    pub message: &'static str,
}

/// A URL that cannot play, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unplayable {
    /// The URL that was checked.
    pub url: String,
    /// Stable failure code.
    pub failure_reason: &'static str,
    /// The user-facing sentence for this failure.
    pub message: String,
}

/// The report for a well-formed URL.
#[derive(Clone, Debug, PartialEq)]
pub enum CheckReport {
    /// The URL plays.
    Playable(Playable),
    /// The URL does not play; the reason says why.
    Unplayable(Unplayable),
}

/// The input is not a usable http(s) URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidUrl;

/// A bare host gets `https://`; blank input is not a URL.
#[must_use]
pub fn normalize_check_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        return Some(trimmed.to_owned());
    }
    Some(format!("https://{trimmed}"))
}

/// Whether the host is a provider played natively by the page.
#[must_use]
pub fn is_native_provider(raw_url: &str) -> bool {
    const NATIVE_HOSTS: &[&str] = &[
        "youtube.com",
        "youtu.be",
        "youtube-nocookie.com",
        "vimeo.com",
    ];
    let Ok(url) = url::Url::parse(raw_url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    NATIVE_HOSTS
        .iter()
        .any(|h| host == **h || host.ends_with(&format!(".{h}")))
}

fn success_message(playback_mode: PlaybackMode, native: bool, is_live: bool) -> &'static str {
    if native {
        "Supported natively — ready to sync in a room."
    } else if playback_mode == PlaybackMode::Relay {
        "Playable via proxy — CORS is handled so rooms can sync it."
    } else if is_live {
        "Live stream detected — playable and syncable."
    } else {
        "Playable — ready to sync in a room."
    }
}

impl ResolveFailure {
    fn code(&self) -> &'static str {
        match self {
            ResolveFailure::SsrfBlocked(_) | ResolveFailure::SourceUnreachable(_) => {
                "source_unreachable"
            }
            ResolveFailure::UnsupportedFormat => "unsupported_format",
            ResolveFailure::MetadataFailed(_) => "metadata_failed",
        }
    }
}

impl ResolveFailure {
    fn message(&self) -> String {
        match self {
            ResolveFailure::SsrfBlocked(_) => {
                "This URL cannot be fetched for security reasons.".to_owned()
            }
            ResolveFailure::UnsupportedFormat => {
                "Progressive MPEG-TS / m2ts streams are not browser-playable. Use an HLS URL."
                    .to_owned()
            }
            ResolveFailure::MetadataFailed(message)
            | ResolveFailure::SourceUnreachable(message) => message.clone(),
        }
    }
}

impl<E, T, D> CheckDeps<E, T, D>
where
    E: Extractor + Sync,
    T: ProbeTransport + Send + Sync,
    D: DnsLookup + Send + Sync,
{
    /// Check `raw` (a URL, or a bare host that gets `https://`).
    ///
    /// # Errors
    /// [`InvalidUrl`] when `raw` is empty, longer than `max_bytes`, or not an
    /// http(s) URL.
    pub async fn check(&self, raw: &str, max_bytes: usize) -> Result<CheckReport, InvalidUrl> {
        if raw.len() > max_bytes {
            return Err(InvalidUrl);
        }
        let normalized = normalize_check_url(raw).ok_or(InvalidUrl)?;
        let parsed = match url::Url::parse(&normalized) {
            Ok(parsed) if parsed.scheme() == "http" || parsed.scheme() == "https" => parsed,
            _ => return Err(InvalidUrl),
        };
        // A configured Jellyfin link is reported as its key-free item page link;
        // a keyed link in an unsupported shape is not a usable URL here.
        let url =
            jellyfin::normalize_pasted(parsed.as_str(), &self.jellyfin).map_err(|_| InvalidUrl)?;
        let resolved = resolve_media_source(ResolveInput {
            url: &url,
            name: None,
            allow: &self.allow,
            dns: &self.dns,
            extractor: &self.extractor,
            cors: &self.cors,
            jellyfin: &self.jellyfin,
        })
        .await;
        Ok(match resolved {
            Ok(media) => {
                let native = is_native_provider(&url);
                CheckReport::Playable(Playable {
                    url: url.clone(),
                    title: media.title.clone(),
                    playback_mode: media.playback_mode,
                    duration_seconds: media.duration_secs,
                    is_live: media.is_live,
                    native,
                    stream_count: media.streams.len(),
                    message: success_message(media.playback_mode, native, media.is_live),
                })
            }
            Err(failure) => CheckReport::Unplayable(Unplayable {
                failure_reason: failure.code(),
                message: failure.message(),
                url,
            }),
        })
    }
}
