//! URL classification for the resolve pipeline: native-provider,
//! direct-extension, MPEG-TS, and Jellyfin/Emby shaping.
//!
//! Split from [`super`](super) to keep `mod.rs` under the 400-line cap;
//! the helpers are re-exported there.

/// Native iframe providers (embedded, never proxied).
pub(crate) const NATIVE_HOSTS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "youtube-nocookie.com",
    "vimeo.com",
];

/// Direct-play file extensions.
pub(crate) const DIRECT_EXTS: &[&str] = &[
    "mp4", "webm", "m3u8", "mpd", "mp3", "ogg", "wav", "flac", "m4a", "aac", "weba", "m4v", "mov",
    "ogv",
];

pub(crate) fn is_native_provider(raw_url: &str) -> bool {
    let Ok(url) = url::Url::parse(raw_url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    NATIVE_HOSTS
        .iter()
        .any(|h| host == **h || host.ends_with(&format!(".{h}")))
}

pub(crate) fn has_direct_extension(raw_url: &str) -> bool {
    let path = raw_url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let ext = path.rsplit('.').next().unwrap_or_default();
    DIRECT_EXTS.contains(&ext)
}

pub(crate) fn can_play_natively(raw_url: &str) -> bool {
    has_direct_extension(raw_url) || is_native_provider(raw_url)
}

/// Progressive MPEG-TS top-level playback (not HLS segments). Browsers cannot
/// play these.
#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "path lowercased above; lowercase literals already match case-insensitively."
)]
pub(crate) fn is_unsupported_mpeg_ts(raw_url: &str) -> bool {
    let Ok(url) = url::Url::parse(raw_url) else {
        return false;
    };
    let path = url.path().to_ascii_lowercase();
    if path.contains(".m3u8") {
        return false;
    }
    if path.ends_with(".m2ts") || path.ends_with(".mts") || path.ends_with(".ts") {
        return true;
    }
    let container = url
        .query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case("container"))
        .map_or_default(|(_, v)| v.to_ascii_lowercase());
    path.ends_with("/stream") && (container == "m2ts" || container == "ts" || container == "mpegts")
}

/// Heuristic Jellyfin/Emby playback path.
pub(crate) fn looks_like_jellyfin_emby(raw_url: &str) -> bool {
    let Ok(url) = url::Url::parse(raw_url) else {
        return false;
    };
    let path = url.path().to_ascii_lowercase();
    let has_videos = path.contains("/videos/") || path.contains("/audio/");
    if !has_videos {
        return false;
    }
    if path.contains(".m3u8") || path.ends_with("/main.m3u8") || path.ends_with("/master.m3u8") {
        return true;
    }
    // Jellyfin 12.4 rejects `api_key` and takes `ApiKey` (SYNC-245); both
    // spellings still mark a Jellyfin/Emby playback path.
    url.query_pairs().any(|(k, _)| {
        k.eq_ignore_ascii_case("mediasourceid")
            || k.eq_ignore_ascii_case("apikey")
            || k.eq_ignore_ascii_case("api_key")
    })
}

/// Force browser-safe remux/transcode params on Jellyfin/Emby HLS URLs.
#[must_use]
pub fn shape_jellyfin_emby(raw_url: &str) -> String {
    if !looks_like_jellyfin_emby(raw_url) {
        return raw_url.to_owned();
    }
    let Ok(mut url) = url::Url::parse(raw_url) else {
        return raw_url.to_owned();
    };
    for (key, value) in [
        ("VideoCodec", "h264"),
        ("AudioCodec", "aac"),
        ("SegmentContainer", "ts"),
    ] {
        let mut pairs: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(k, _)| !k.eq_ignore_ascii_case(key))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        pairs.push((key.to_owned(), value.to_owned()));
        url.query_pairs_mut().clear();
        for (k, v) in &pairs {
            url.query_pairs_mut().append_pair(k, v);
        }
    }
    url.to_string()
}
