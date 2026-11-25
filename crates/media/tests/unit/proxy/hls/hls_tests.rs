//! HLS rewrite over Jellyfin-shaped playlists (SYNC-245): children are
//! relative URIs that carry `ApiKey`. Every child must become a proxy path
//! and no key may survive in the rewritten body.

use std::collections::{HashMap, HashSet};

use url::Url;

use bakawatch_media::proxy::hls::{collect_child_urls, rewrite_body};

const KEY: &str = "SECRETKEY123";

/// A Jellyfin 12.4 style master: relative `main.m3u8` children with the key.
fn jellyfin_master() -> String {
    format!(
        "#EXTM3U\n\
         #EXT-X-VERSION:3\n\
         #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aac\",NAME=\"English\",LANGUAGE=\"eng\",DEFAULT=YES,AUTOSELECT=YES,URI=\"main.m3u8?MediaSourceId=abc&AudioStreamIndex=1&ApiKey={KEY}\"\n\
         #EXT-X-STREAM-INF:BANDWIDTH=8000000,RESOLUTION=1920x1080,CODECS=\"avc1.640028,mp4a.40.2\",AUDIO=\"aac\"\n\
         main.m3u8?MediaSourceId=abc&VideoCodec=h264&ApiKey={KEY}\n"
    )
}

/// A Jellyfin media playlist: relative segment URIs with the key.
fn jellyfin_media() -> String {
    format!(
        "#EXTM3U\n\
         #EXT-X-VERSION:3\n\
         #EXT-X-TARGETDURATION:10\n\
         #EXT-X-MAP:URI=\"hls1/main/-1.mp4?ApiKey={KEY}\"\n\
         #EXTINF:10.0,\n\
         hls1/main/0.ts?runtimeTicks=0&ApiKey={KEY}\n\
         #EXTINF:10.0,\n\
         hls1/main/1.ts?runtimeTicks=100000000&ApiKey={KEY}\n\
         #EXT-X-ENDLIST\n"
    )
}

/// Mint a fake token per URL, as the live rewrite does, and rewrite.
fn rewrite(text: &str, base: &str) -> (String, Vec<String>) {
    let base = Url::parse(base).expect("base url");
    let playlist = m3u8_rs::parse_playlist_res(text.as_bytes()).expect("playlist parses");
    let urls = collect_child_urls(&playlist, text, &base);
    let mut map = HashMap::new();
    for (index, url) in urls.iter().enumerate() {
        map.insert(url.clone(), format!("/api/media/proxy/tok{index}"));
    }
    let rewritten = rewrite_body(text, &base, &map, &HashSet::new());
    (rewritten, urls)
}

#[test]
fn master_relative_children_are_all_minted_and_keyless() {
    let (out, urls) = rewrite(
        &jellyfin_master(),
        &format!("https://jf.example/Videos/abc/master.m3u8?MediaSourceId=abc&ApiKey={KEY}"),
    );
    assert_eq!(urls.len(), 2, "audio and variant children: {urls:?}");
    assert!(
        urls.iter()
            .all(|u| u.starts_with("https://jf.example/Videos/abc/main.m3u8?")),
        "children resolve against the master URL: {urls:?}"
    );
    assert!(!out.contains(KEY), "key leaked into master: {out}");
    assert!(!out.contains("ApiKey"), "query left in master: {out}");
    assert!(out.contains("URI=\"/api/media/proxy/tok"), "{out}");
    assert!(out.contains("\n/api/media/proxy/tok"), "{out}");
    assert!(
        !out.contains("main.m3u8?"),
        "relative child left raw: {out}"
    );
}

#[test]
fn media_relative_segments_are_all_minted_and_keyless() {
    let (out, urls) = rewrite(
        &jellyfin_media(),
        &format!("https://jf.example/Videos/abc/main.m3u8?MediaSourceId=abc&ApiKey={KEY}"),
    );
    assert_eq!(urls.len(), 3, "init map plus two segments: {urls:?}");
    assert!(!out.contains(KEY), "key leaked into media playlist: {out}");
    assert!(out.contains("URI=\"/api/media/proxy/tok"), "{out}");
    assert_eq!(out.matches("/api/media/proxy/tok").count(), 3, "{out}");
    assert!(out.contains("#EXT-X-ENDLIST"), "layout kept: {out}");
}
