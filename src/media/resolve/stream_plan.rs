//! `direct` vs `relay` plan (T19, PLAN §2.5).
//!
//! Mirrors the old `stream-plan.ts` + `requires-relay.ts`: native providers
//! play direct without a probe; private/loopback hosts and SoundCloud-family
//! hosts always relay; otherwise the CORS probe decides.

use crate::media::resolve::PlaybackMode;
use crate::media::url_safety::ip::is_blocked_ip;

/// Hosts that pass a CORS probe but still reject browser playback
/// (hotlink Referer, signed cookies, CDN ACL). Always relay these.
const RELAY_HOST_SUFFIXES: &[&str] = &["soundcloud.com", "sndcdn.com", "soundcloud.cloud"];

/// True when the URL must be served through our relay: literal private or
/// loopback IP, or a SoundCloud-family host. Unparseable URLs are not forced
/// to relay here; the SSRF gate already rejected them.
#[must_use]
pub fn host_requires_relay(raw_url: &str) -> bool {
    let Ok(url) = url::Url::parse(raw_url) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return is_blocked_ip(ip);
    }
    let lower = host.to_ascii_lowercase();
    RELAY_HOST_SUFFIXES
        .iter()
        .any(|suffix| lower == **suffix || lower.ends_with(&format!(".{suffix}")))
}

/// Decide the playback mode for already-resolved URLs.
#[must_use]
pub fn plan(
    playable_url: &str,
    source_url: &str,
    is_native_provider: bool,
    cors_allowed: bool,
) -> PlaybackMode {
    if is_native_provider {
        return PlaybackMode::Direct;
    }
    // The CDN host alone is not enough: a SoundCloud page URL with a generic
    // CDN playable URL still needs the relay.
    if host_requires_relay(playable_url) || host_requires_relay(source_url) {
        return PlaybackMode::Relay;
    }
    if cors_allowed {
        PlaybackMode::Direct
    } else {
        PlaybackMode::Relay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_provider_is_direct_without_probe() {
        assert_eq!(
            plan(
                "https://www.youtube.com/watch?v=x",
                "https://www.youtube.com/watch?v=x",
                true,
                false
            ),
            PlaybackMode::Direct
        );
    }

    #[test]
    fn cors_allowed_means_direct() {
        assert_eq!(
            plan(
                "https://cdn.example/v.mp4",
                "https://example.com/v",
                false,
                true
            ),
            PlaybackMode::Direct
        );
    }

    #[test]
    fn cors_blocked_means_relay() {
        assert_eq!(
            plan(
                "https://cdn.example/v.mp4",
                "https://example.com/v",
                false,
                false
            ),
            PlaybackMode::Relay
        );
    }

    #[test]
    fn private_host_relays_even_when_cors_allowed() {
        assert_eq!(
            plan(
                "http://192.168.1.20/v.m3u8",
                "http://192.168.1.20/v.m3u8",
                false,
                true
            ),
            PlaybackMode::Relay
        );
        assert_eq!(
            plan(
                "http://127.0.0.1/v.mp4",
                "http://127.0.0.1/v.mp4",
                false,
                true
            ),
            PlaybackMode::Relay
        );
    }

    #[test]
    fn soundcloud_relays_on_either_url() {
        assert_eq!(
            plan(
                "https://cf-media.sndcdn.com/x.mp3",
                "https://soundcloud.com/artist/track",
                false,
                true
            ),
            PlaybackMode::Relay
        );
        assert_eq!(
            plan(
                "https://cdn.example/v.mp3",
                "https://soundcloud.com/artist/track",
                false,
                true
            ),
            PlaybackMode::Relay
        );
    }
}
