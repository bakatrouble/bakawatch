//! Classifier and normalization cases for Jellyfin links.

use super::*;

use bakawatch_media::resolve::jellyfin::{
    LinkKind, carries_server_key, classify, normalize_pasted,
};
use url::Url;

#[test]
fn item_page_fragment_is_classified() {
    let servers = [jf("https://jf.example", KEY)];
    let raw = format!("https://jf.example/web/#/details?id={EP}&serverId=srv1");
    let found = classify(&raw, &servers).expect("item page");
    assert_eq!(found.kind, LinkKind::ItemPage);
    assert_eq!(found.item_id, EP);
}

#[test]
fn download_and_stream_shapes_are_classified() {
    let servers = [jf("https://jf.example", KEY)];
    let download = format!("https://jf.example/Items/{EP}/Download?ApiKey={KEY}");
    assert_eq!(
        classify(&download, &servers).map(|l| l.kind),
        Some(LinkKind::Download)
    );
    let stream = format!("https://jf.example/Videos/{EP}/master.m3u8?ApiKey={KEY}");
    let found = classify(&stream, &servers).expect("stream");
    assert_eq!(found.kind, LinkKind::Stream);
    assert_eq!(found.item_id, EP);
    let main = format!("https://jf.example/Videos/{EP}/stream.mp4?Static=true");
    assert_eq!(
        classify(&main, &servers).map(|l| l.kind),
        Some(LinkKind::Stream)
    );
}

#[test]
fn base_path_prefix_is_honoured() {
    let servers = [jf("https://jf.example/jellyfin", KEY)];
    let under = format!("https://jf.example/jellyfin/web/#/details?id={EP}");
    assert!(classify(&under, &servers).is_some());
    let outside = format!("https://jf.example/web/#/details?id={EP}");
    assert!(classify(&outside, &servers).is_none());
}

#[test]
fn other_origins_and_bad_ids_are_not_jellyfin_links() {
    let servers = [jf("https://jf.example", KEY)];
    let other_host = format!("https://evil.example/Items/{EP}/Download?ApiKey={KEY}");
    assert!(classify(&other_host, &servers).is_none());
    assert!(!carries_server_key(&other_host, &servers));
    let other_port = format!("https://jf.example:8443/Items/{EP}/Download");
    assert!(classify(&other_port, &servers).is_none());
    let traversal = "https://jf.example/Items/../../Download";
    assert!(classify(traversal, &servers).is_none());
    let short_id = "https://jf.example/Items/abc/Download";
    assert!(classify(short_id, &servers).is_none());
    let non_hex = format!("https://jf.example/Items/{}/Download", "z".repeat(32));
    assert!(classify(&non_hex, &servers).is_none());
}

#[test]
fn download_link_normalizes_to_key_free_item_page() {
    let servers = [jf("https://jf.example", KEY)];
    let raw = format!("https://jf.example/Items/{EP}/Download?ApiKey={KEY}");
    let normalized = normalize_pasted(&raw, &servers).expect("supported");
    assert_eq!(
        normalized,
        format!("https://jf.example/web/#/details?id={EP}")
    );
    assert!(!normalized.contains(KEY));
}

#[test]
fn keyed_unsupported_shape_on_a_configured_server_is_refused() {
    let servers = [jf("https://jf.example", KEY)];
    let raw = format!("https://jf.example/System/Info?ApiKey={KEY}");
    assert!(carries_server_key(&raw, &servers));
    assert!(normalize_pasted(&raw, &servers).is_err());
    let lower = format!("https://jf.example/System/Info?api_key={KEY}");
    assert!(normalize_pasted(&lower, &servers).is_err());
}

#[test]
fn unrelated_urls_pass_through_unchanged() {
    let servers = [jf("https://jf.example", KEY)];
    let plain = "https://cdn.example/clip.mp4?ApiKey=not-ours";
    assert_eq!(normalize_pasted(plain, &servers).as_deref(), Ok(plain));
    assert_eq!(normalize_pasted(plain, &[]).as_deref(), Ok(plain));
}

#[test]
fn both_api_key_spellings_shape_the_playback_url() {
    for name in ["ApiKey", "api_key"] {
        let raw = format!("https://jf.example/Videos/{EP}/master.m3u8?{name}={KEY}");
        let shaped = bakawatch_media::resolve::shape_jellyfin_emby(&raw);
        let url = Url::parse(&shaped).expect("url");
        assert_eq!(param(&url, "VideoCodec").as_deref(), Some("h264"), "{name}");
        assert_eq!(param(&url, "AudioCodec").as_deref(), Some("aac"), "{name}");
        assert_eq!(
            param(&url, "SegmentContainer").as_deref(),
            Some("ts"),
            "{name}"
        );
    }
}
