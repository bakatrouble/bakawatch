//! Telemetry value redaction: one helper for every span field
//! and log attribute shipped to the collector.
//!
//! The media pipeline and the store-adjacent spans redact through this
//! single copy instead of each crate carrying its own. Room ids are petname
//! slugs (see [`crate::slugs`]) and pass through as the raw slug: the slug
//! is also the room's join link, so it carries no more secrecy than the URL
//! the browser already shows. Item ids stay hashed client-side; usernames
//! hash to a stable `user:<sha256-8>` pseudonym here. Secrets, proxy tokens,
//! emails, and media URLs (beyond scheme://host) never leave the process.

use sha2::{Digest, Sha256};

/// Redact one telemetry value: `[REDACTED]`, `[REDACTED_EMAIL]`, a
/// `user:<sha256-8>` pseudonym, a host-only URL, or the value unchanged.
/// Room slugs pass through raw (see the module docs). Key matching is
/// case-insensitive; value-shape checks apply regardless of key.
#[must_use]
pub fn redact(key: &str, value: &str) -> String {
    let k = key.to_lowercase();
    // Secret-bearing keys: credentials, tokens, sessions, capabilities.
    if [
        "usersecret",
        "joinpassword",
        "password",
        "passwd",
        "token",
        "secret",
    ]
    .iter()
    .chain(["session", "cookie", "authorization", "capabilit"].iter())
    .any(|s| k.contains(s))
    {
        return "[REDACTED]".to_owned();
    }
    // Media proxy token path segments: keep the shape, drop the token.
    if value.contains("/api/media/proxy/") {
        return redact_proxy_path(value);
    }
    // User ids and usernames hash to a stable pseudonym. Room display names
    // never ship raw either: the slug is the telemetry key, so
    // every key spelling (`displayName`, `display_name`, `roomDisplayName`)
    // pseudonymizes. Separators are stripped before matching so snake_case
    // spellings cannot leak.
    let flat: String = k.chars().filter(|c| *c != '_' && *c != '-').collect();
    if k.contains("user") || k.contains("username") || flat.contains("displayname") {
        return pseudonym("user", value);
    }
    // Email addresses never leave the process.
    if k.contains("email") || contains_email(value) {
        return "[REDACTED_EMAIL]".to_owned();
    }
    // Full media URLs collapse to scheme://host[:port].
    if let Some(host) = host_of_url(value) {
        return host;
    }
    value.to_owned()
}

fn pseudonym(kind: &str, value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    let hex = digest[..4]
        .iter()
        .fold(String::with_capacity(8), |mut hex, b| {
            let _ = std::fmt::Write::write_fmt(&mut hex, format_args!("{b:02x}"));
            hex
        });
    format!("{kind}:{hex}")
}

fn redact_proxy_path(value: &str) -> String {
    let marker = "/api/media/proxy/";
    let Some(start) = value.find(marker) else {
        return value.to_owned();
    };
    let after = &value[start + marker.len()..];
    let end = after.find('/').unwrap_or(after.len());
    format!("{}{marker}[REDACTED]{}", &value[..start], &after[end..])
}

fn contains_email(value: &str) -> bool {
    value.split_whitespace().any(|token| {
        let token = token.trim_matches(|c: char| c.is_ascii_punctuation() && c != '@');
        match token.split_once('@') {
            Some((local, domain)) => {
                !local.is_empty() && domain.contains('.') && !domain.starts_with('.')
            }
            None => false,
        }
    })
}

fn host_of_url(value: &str) -> Option<String> {
    let url = url::Url::parse(value.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_secrets() {
        for key in [
            "userSecret",
            "joinPassword",
            "password",
            "token",
            "proxyToken",
            "session",
            "cookie",
            "viewerCapabilities",
            "capabilities",
        ] {
            assert_eq!(redact(key, "s3cret-value"), "[REDACTED]", "{key}");
        }
    }

    #[test]
    fn redact_proxy_token_path() {
        let out = redact("path", "/api/media/proxy/abc123token/seg/file.m3u8");
        assert!(!out.contains("abc123token"), "{out}");
        assert!(out.contains("[REDACTED]"), "{out}");
        assert!(out.contains("/api/media/proxy/"), "{out}");
    }

    #[test]
    fn redact_media_url_to_host() {
        assert_eq!(
            redact("mediaUrl", "https://cdn.example.com:8080/x/y.m3u8?token=z"),
            "https://cdn.example.com:8080"
        );
        assert_eq!(
            redact("url", "http://example.com/a/b?x=1"),
            "http://example.com"
        );
        // Query strings and embedded tokens never leave the process.
        assert_eq!(
            redact("src", "https://media.example.com/v/a.mp4?sig=abc&exp=9"),
            "https://media.example.com"
        );
    }

    #[test]
    fn redact_email_username_user() {
        assert_eq!(redact("email", "a@b.com"), "[REDACTED_EMAIL]");
        assert_eq!(
            redact("note", "contact alice@example.com please"),
            "[REDACTED_EMAIL]"
        );
        let user = redact("username", "alice");
        assert!(user.starts_with("user:") && user.len() == 13, "{user}");
        assert_eq!(redact("username", "alice"), redact("userId", "alice"));
        // Key-spelling variants hash to the same stable pseudonym.
        assert_eq!(redact("displayName", "alice"), user);
        assert_ne!(redact("username", "alice"), redact("username", "bob"));
    }

    #[test]
    fn redact_room_slug_passthrough() {
        // Room ids are petname slugs and ship raw: the slug is
        // also the room's join link, so it is not hashed.
        let slug = "breathlessly-affable-adjutant";
        assert_eq!(redact("roomId", slug), slug);
        assert_eq!(redact("room", slug), slug);
        assert_eq!(redact("room_id", slug), slug);
    }

    #[test]
    fn redact_passthrough() {
        assert_eq!(redact("http_method", "POST"), "POST");
        assert_eq!(redact("http_route", "/api/health"), "/api/health");
    }

    #[test]
    fn room_display_name_never_raw() {
        // The display name never reaches telemetry or logs; the
        // slug (`roomId`) is the only room key that ships raw. Every key
        // spelling pseudonymizes (separators are stripped before matching),
        // and the ws dispatch log fields carry no display-name field at
        // all (msg_type, outcome, elapsed_ms, room, user).
        for key in [
            "displayName",
            "display_name",
            "display-name",
            "roomDisplayName",
            "room_display_name",
        ] {
            let out = redact(key, "Cozy Movie Night");
            assert_ne!(out, "Cozy Movie Night", "{key} leaked raw");
            assert!(
                out.starts_with("user:") && out.len() == 13,
                "{key} -> {out}"
            );
        }
        assert_eq!(redact("roomId", "plain-slug"), "plain-slug");
    }
}
