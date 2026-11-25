use bakawatch_telemetry::redact::*;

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
