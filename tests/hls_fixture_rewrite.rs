//! HLS master-playlist rewrite against a real fixture.
//!
//! The playlist below mirrors `/tmp/opencode/hls-fixture/master.m3u8`,
//! generated with ffmpeg (testsrc 1280x720 + sine audio, 4 s) and served
//! over plain HTTP to confirm the shape: two variants (`low.m3u8`
//! 640x360, `high.m3u8` 1280x720), each a 4 s VOD segment list. The test
//! itself uses a fake DNS and [`Store`]:
//! no network.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::net::IpAddr;

use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::{DnsLookup, DnsLookupError};
use bakawatch_media::proxy::{HlsRewrite, HlsRewriteOutcome, ProxyHls};
use bakawatch_store::repos::tokens::ProxyPayload;
use bakawatch_store::test_helpers::live_store;

#[derive(Clone, Default)]
struct FixtureDns;

impl DnsLookup for FixtureDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        match hostname {
            "cdn.example" => Ok(vec!["93.184.216.34".parse().unwrap()]),
            _ => Err(DnsLookupError::Failed(hostname.to_owned())),
        }
    }
}

/// Byte-identical to the served ffmpeg fixture master playlist, except the
/// host (fake DNS only knows `cdn.example`).
const FIXTURE_MASTER: &str = "#EXTM3U\n\
    #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\n\
    low.m3u8\n\
    #EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720\n\
    high.m3u8\n";

#[tokio::test]
async fn fixture_master_rewrite_keeps_variants_and_stays_same_origin() {
    let store = live_store().await;
    let hls = ProxyHls::new(store.clone(), FixtureDns, AllowList::empty());
    let target = "https://cdn.example/hls/master.m3u8";
    let outcome = hls
        .rewrite_playlist(
            FIXTURE_MASTER.as_bytes().to_vec(),
            "application/vnd.apple.mpegurl".to_owned(),
            target.to_owned(),
            ProxyPayload {
                url: target.to_owned(),
                playlist_body: None,
                referer: None,
                user_agent: None,
                room_id: None,
                media_id: None,
                created_at_ms: 0,
            },
        )
        .await;
    let HlsRewriteOutcome::Rewritten { body, .. } = outcome else {
        panic!("fixture master playlist must be rewritten");
    };
    let text = std::str::from_utf8(&body).expect("rewritten body is utf-8");
    assert_eq!(
        text.matches("#EXT-X-STREAM-INF").count(),
        2,
        "both variants survive the rewrite"
    );
    assert!(
        !text.contains("cdn.example"),
        "no upstream URL leaks into the rewritten playlist"
    );
    assert!(
        !text.contains("http://") && !text.contains("https://"),
        "no raw http(s) URI remains"
    );
    let proxies: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("/api/media/proxy/"))
        .collect();
    assert_eq!(proxies.len(), 2, "each variant becomes a proxy path");
    for line in text.lines() {
        let bare = line.trim();
        if !bare.is_empty() && !bare.starts_with('#') {
            assert!(
                bare.starts_with("/api/media/proxy/"),
                "every URI line is a same-origin proxy path, got {bare:?}"
            );
        }
    }
}
