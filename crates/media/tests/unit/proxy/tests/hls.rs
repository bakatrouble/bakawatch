//! [`ProxyHls`](bakawatch_media::proxy::hls::ProxyHls) tests: the live token repo,
//! fake DNS, scripted playlists, no network.

use std::time::Duration;

use super::FakeDns;
use super::token_repo;
use bakawatch_egress::guard::AllowList;
use bakawatch_media::proxy::hls::ProxyHls;
use bakawatch_media::proxy::hooks::{HlsRewrite, HlsRewriteOutcome};
use bakawatch_store::Store;
use bakawatch_store::tokens::{ProxyPayload, url_sha256_hex};
use bakawatch_store::valkey::keys;

fn rewriter(store: Store) -> ProxyHls<FakeDns> {
    ProxyHls::new(store, FakeDns, AllowList::empty())
}

fn parent_payload(url: &str) -> ProxyPayload {
    ProxyPayload {
        url: url.to_owned(),
        playlist_body: None,
        referer: Some("https://app.example/".to_owned()),
        user_agent: Some("test-ua/1.0".to_owned()),
        room_id: Some("room-1".to_owned()),
        media_id: Some("item-9".to_owned()),
        created_at_ms: 0,
    }
}

/// Proxy tokens embedded in a rewritten body, in order of appearance.
fn proxy_tokens(body: &[u8]) -> Vec<String> {
    const PREFIX: &str = "/api/media/proxy/";
    let text = std::str::from_utf8(body).expect("rewritten body is utf-8");
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(pos) = rest.find(PREFIX) {
        let start = pos + PREFIX.len();
        if start >= rest.len() {
            break;
        }
        let token: String = rest[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if !token.is_empty() {
            out.push(token.clone());
        }
        rest = &rest[start + token.len().max(1)..];
    }
    out
}

async fn rewrite(hls: &ProxyHls<FakeDns>, body: &str, target: &str) -> HlsRewriteOutcome {
    hls.rewrite_playlist(
        body.as_bytes().to_vec(),
        "application/vnd.apple.mpegurl".to_owned(),
        target.to_owned(),
        parent_payload(target),
    )
    .await
}

const MASTER: &str = "#EXTM3U\n\
    #EXT-X-VERSION:3\n\
    #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\n\
    low.m3u8\n\
    #EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720\n\
    https://cdn.example/hls/high.m3u8\n\
    #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"en\",DEFAULT=YES,AUTOSELECT=YES,LANGUAGE=\"en\",URI=\"audio.m3u8\"\n\
    #EXT-X-SESSION-DATA:DATA-ID=\"com.example.title\",URI=\"sess.json\"\n";

#[tokio::test]
async fn master_variants_media_and_session_uris_are_rewritten() {
    let (_valkey, store) = token_repo().await;
    let hls = rewriter(store.clone());
    let target = "https://cdn.example/hls/master.m3u8";
    let HlsRewriteOutcome::Rewritten { body, content_type } = rewrite(&hls, MASTER, target).await
    else {
        panic!("master playlist must be rewritten");
    };
    assert_eq!(content_type, "application/vnd.apple.mpegurl; charset=utf-8");
    let text = std::str::from_utf8(&body).expect("utf8");
    assert!(!text.contains("cdn.example"), "no upstream URL leaks");
    let tokens = proxy_tokens(&body);
    assert_eq!(tokens.len(), 4, "two variants + media + session data");
    let mut urls = Vec::new();
    for token in &tokens {
        let payload = store
            .tokens
            .token_get(token)
            .await
            .expect("store reads")
            .expect("child token minted");
        assert_eq!(
            payload.referer.as_deref(),
            Some("https://app.example/"),
            "children inherit the parent referer"
        );
        assert_eq!(payload.user_agent.as_deref(), Some("test-ua/1.0"));
        assert_eq!(payload.room_id.as_deref(), Some("room-1"));
        assert_eq!(payload.media_id.as_deref(), Some("item-9"));
        urls.push(payload.url);
    }
    assert!(urls.contains(&"https://cdn.example/hls/low.m3u8".to_owned()));
    assert!(urls.contains(&"https://cdn.example/hls/high.m3u8".to_owned()));
    assert!(urls.contains(&"https://cdn.example/hls/audio.m3u8".to_owned()));
    assert!(urls.contains(&"https://cdn.example/hls/sess.json".to_owned()));
}

const MEDIA: &str = "#EXTM3U\n\
    #EXT-X-VERSION:3\n\
    #EXT-X-TARGETDURATION:10\n\
    #EXT-X-MEDIA-SEQUENCE:0\n\
    #EXT-X-KEY:METHOD=AES-128,URI=\"https://cdn.example/hls/key.bin\"\n\
    #EXT-X-MAP:URI=\"init.mp4\"\n\
    #EXTINF:10.0,\n\
    seg0.ts\n\
    #EXTINF:10.0,\n\
    seg1.ts\n\
    #EXT-X-ENDLIST\n";

#[tokio::test]
async fn media_segments_key_and_map_uris_are_rewritten() {
    let (_valkey, store) = token_repo().await;
    let hls = rewriter(store.clone());
    let target = "https://cdn.example/hls/media.m3u8";
    let HlsRewriteOutcome::Rewritten { body, .. } = rewrite(&hls, MEDIA, target).await else {
        panic!("media playlist must be rewritten");
    };
    let text = std::str::from_utf8(&body).expect("utf8");
    assert!(text.contains("#EXTINF:10.0,"), "segment tags survive");
    assert!(text.contains("#EXT-X-ENDLIST"), "endlist survives");
    assert!(!text.contains("cdn.example"), "no upstream URL leaks");
    let tokens = proxy_tokens(&body);
    assert_eq!(tokens.len(), 4, "key + map + two segments");
    let key_token = &tokens[0];
    let key_payload = store
        .tokens
        .token_get(key_token)
        .await
        .expect("store reads")
        .expect("key token minted");
    assert_eq!(key_payload.url, "https://cdn.example/hls/key.bin");
    let map_payload = store
        .tokens
        .token_get(&tokens[1])
        .await
        .expect("store reads")
        .expect("map token minted");
    assert_eq!(
        map_payload.url, "https://cdn.example/hls/init.mp4",
        "relative map URI resolves against the playlist URL"
    );
}

#[tokio::test]
async fn private_child_is_dropped_with_a_comment() {
    let (_valkey, store) = token_repo().await;
    let hls = rewriter(store.clone());
    let target = "https://cdn.example/hls/media.m3u8";
    let body = "#EXTM3U\n\
        #EXT-X-VERSION:3\n\
        #EXT-X-TARGETDURATION:10\n\
        #EXT-X-KEY:METHOD=AES-128,URI=\"http://evil.internal/key.bin\"\n\
        #EXTINF:10.0,\n\
        seg0.ts\n\
        #EXTINF:10.0,\n\
        http://evil.internal/seg1.ts\n\
        #EXT-X-ENDLIST\n";
    let HlsRewriteOutcome::Rewritten { body, .. } = rewrite(&hls, body, target).await else {
        panic!("playlist with blocked children still rewrites the rest");
    };
    let text = std::str::from_utf8(&body).expect("utf8");
    assert!(
        !text.contains("evil.internal"),
        "private URLs are never passed through or echoed"
    );
    assert_eq!(
        text.matches("#EXT-X-PROXY-BLOCKED").count(),
        2,
        "key line and segment line each become a comment"
    );
    assert!(
        text.contains("seg0.ts") || text.contains("/api/media/proxy/"),
        "the public segment is still rewritten"
    );
}

#[tokio::test]
async fn part_and_preload_hint_uris_are_rewritten() {
    let (_valkey, store) = token_repo().await;
    let hls = rewriter(store.clone());
    let target = "https://cdn.example/hls/ll.m3u8";
    let body = "#EXTM3U\n\
        #EXT-X-VERSION:9\n\
        #EXT-X-TARGETDURATION:10\n\
        #EXT-X-MEDIA-SEQUENCE:100\n\
        #EXT-X-SERVER-CONTROL:PART-HOLD-BACK=2.0\n\
        #EXT-X-PART:DURATION=1.0,URI=\"part100.0.m4s\"\n\
        #EXT-X-PRELOAD-HINT:TYPE=MAP,URI=\"map.mp4\"\n\
        #EXTINF:10.0,\n\
        seg100.ts\n";
    let HlsRewriteOutcome::Rewritten { body, .. } = rewrite(&hls, body, target).await else {
        panic!("low-latency playlist must be rewritten");
    };
    let text = std::str::from_utf8(&body).expect("utf8");
    assert!(
        text.contains("#EXT-X-SERVER-CONTROL:PART-HOLD-BACK=2.0"),
        "unknown tags survive byte-for-byte"
    );
    assert!(
        !text.contains("part100.0.m4s") && !text.contains("map.mp4"),
        "part and preload-hint URIs are rewritten, not passed through"
    );
    assert_eq!(proxy_tokens(&body).len(), 3, "part + hint + segment");
}

#[tokio::test]
async fn cache_hit_avoids_remint() {
    let (valkey, store) = token_repo().await;
    let hls = rewriter(store.clone());
    let target = "https://cdn.example/hls/media.m3u8";
    let HlsRewriteOutcome::Rewritten {
        body: first_body, ..
    } = rewrite(&hls, MEDIA, target).await
    else {
        panic!("first rewrite must produce a body");
    };
    assert_eq!(
        proxy_tokens(&first_body).len(),
        4,
        "key + map + two segments minted"
    );
    let HlsRewriteOutcome::Rewritten {
        body: second_body, ..
    } = rewrite(&hls, MEDIA, target).await
    else {
        panic!("second rewrite must hit the cache");
    };
    assert_eq!(first_body, second_body, "cache hit serves the same body");

    // Drop the by-url index entries, standing in for expiry past the 7 d TTL.
    // The HLS cache (15 s, Instant-based) still shields the playlist, so the
    // body comes back unchanged: a cache hit mints no new child tokens.
    for token_url in [
        "https://cdn.example/hls/key.bin",
        "https://cdn.example/hls/init.mp4",
        "https://cdn.example/hls/seg0.ts",
        "https://cdn.example/hls/seg1.ts",
    ] {
        valkey
            .kv
            .del(&keys::media_proxy_by_url(&url_sha256_hex(token_url)))
            .await;
    }
    let HlsRewriteOutcome::Rewritten {
        body: cached_body, ..
    } = rewrite(&hls, MEDIA, target).await
    else {
        panic!("default TTL still hits the cache after by-url expiry");
    };
    assert_eq!(
        cached_body, first_body,
        "HLS cache hit mints nothing even with a cold by-url index"
    );

    // Zero TTL bypasses the cache; with the by-url index cold, every child
    // is minted afresh under a new token.
    let zero_ttl =
        ProxyHls::new(store.clone(), FakeDns, AllowList::empty()).with_ttl(Duration::ZERO);
    let HlsRewriteOutcome::Rewritten {
        body: fresh_body, ..
    } = rewrite(&zero_ttl, MEDIA, target).await
    else {
        panic!("zero-TTL rewrite still produces a body");
    };
    let old_tokens = proxy_tokens(&first_body);
    let fresh_tokens = proxy_tokens(&fresh_body);
    assert_eq!(fresh_tokens.len(), 4, "zero TTL rewrites every child");
    assert!(
        fresh_tokens.iter().all(|t| !old_tokens.contains(t)),
        "zero TTL always re-mints"
    );
}

#[tokio::test]
async fn non_hls_body_passes_through() {
    let (_valkey, store) = token_repo().await;
    let hls = rewriter(store.clone());
    for body in [
        "{\"playable\":true}".as_bytes(),
        b"\xff\xfe invalid utf-16".as_slice(),
    ] {
        let outcome = hls
            .rewrite_playlist(
                body.to_vec(),
                "application/json".to_owned(),
                "https://cdn.example/v.mp4".to_owned(),
                parent_payload("https://cdn.example/v.mp4"),
            )
            .await;
        assert_eq!(outcome, HlsRewriteOutcome::Passthrough);
    }
    assert!(
        store
            .tokens
            .by_url_get(&url_sha256_hex("https://cdn.example/v.mp4"))
            .await
            .expect("index get")
            .is_none(),
        "passthrough mints nothing"
    );
}
