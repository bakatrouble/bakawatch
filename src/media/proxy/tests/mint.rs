//! Mint, URL dedupe, sliding TTL, and synthetic-playlist tests.

use crate::media::proxy::mint::{mint_or_reuse, mint_synthetic_playlist};
use crate::media::proxy::store::{MemoryTokenStore, TokenStore};
use crate::media::proxy::token::{MintError, MintMeta, url_sha256_hex};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::dns::{DnsLookup, DnsLookupError};
use crate::storage::valkey::conn::MEDIA_PROXY_TTL_SECS;

struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<std::net::IpAddr>, DnsLookupError> {
        match hostname {
            "cdn.example" | "anchor.example" => Ok(vec!["93.184.216.34".parse().unwrap()]),
            _ => Err(DnsLookupError::Failed(hostname.to_owned())),
        }
    }
}

fn meta() -> MintMeta {
    MintMeta {
        playlist_body: None,
        referer: Some("https://app.example/".to_owned()),
        user_agent: Some("test-ua".to_owned()),
        room_id: Some("room-1".to_owned()),
        media_id: Some("item-1".to_owned()),
    }
}

#[tokio::test]
async fn mint_stores_payload_with_ttl() {
    let store = MemoryTokenStore::with_clock(1_000);
    let token = mint_or_reuse(
        &store,
        &FakeDns,
        &AllowList::empty(),
        "https://cdn.example/v.mp4",
        meta(),
        1_000_000,
    )
    .await
    .expect("mint");
    let payload = store
        .token_get(&token)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(payload.url, "https://cdn.example/v.mp4");
    assert_eq!(payload.room_id.as_deref(), Some("room-1"));
    assert_eq!(payload.created_at_ms, 1_000_000);
    assert_eq!(
        store.token_expires_at(&token),
        Some(1_000 + MEDIA_PROXY_TTL_SECS)
    );
}

#[tokio::test]
async fn mint_dedupes_by_url_and_upgrades_meta() {
    let store = MemoryTokenStore::with_clock(2_000);
    let allow = AllowList::empty();
    let first = mint_or_reuse(
        &store,
        &FakeDns,
        &allow,
        "https://cdn.example/v.mp4",
        MintMeta::default(),
        2_000_000,
    )
    .await
    .expect("first mint");
    store.advance(100);
    let second = mint_or_reuse(
        &store,
        &FakeDns,
        &allow,
        "https://cdn.example/v.mp4",
        meta(),
        2_100_000,
    )
    .await
    .expect("second mint");
    assert_eq!(first, second, "same URL reuses the token");
    let payload = store
        .token_get(&first)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(payload.referer.as_deref(), Some("https://app.example/"));
    // Sliding TTL: refreshed at t=2100, not stuck at the first mint.
    assert_eq!(
        store.token_expires_at(&first),
        Some(2_100 + MEDIA_PROXY_TTL_SECS)
    );
}

#[tokio::test]
async fn mint_recovers_from_dangling_by_url_index() {
    let store = MemoryTokenStore::with_clock(3_000);
    let allow = AllowList::empty();
    let url = "https://cdn.example/v.mp4";
    let stale = "stale-token".to_owned();
    store
        .by_url_put(&url_sha256_hex(url), &stale, MEDIA_PROXY_TTL_SECS)
        .await
        .expect("index");
    let token = mint_or_reuse(&store, &FakeDns, &allow, url, meta(), 3_000_000)
        .await
        .expect("mint");
    assert_ne!(token, stale);
    assert!(store.token_get(&token).await.expect("get").is_some());
}

#[tokio::test]
async fn mint_rejects_unsafe_url_before_touching_store() {
    let store = MemoryTokenStore::with_clock(4_000);
    let err = mint_or_reuse(
        &store,
        &FakeDns,
        &AllowList::empty(),
        "http://169.254.169.254/latest",
        meta(),
        4_000_000,
    )
    .await
    .expect_err("metadata IP must be refused");
    assert!(matches!(err, MintError::SsrfBlocked(_)));
}

#[tokio::test]
async fn synthetic_mint_serves_body_without_by_url_index() {
    let store = MemoryTokenStore::with_clock(5_000);
    let token = mint_synthetic_playlist(
        &store,
        &FakeDns,
        &AllowList::empty(),
        "#EXTM3U\n".to_owned(),
        "https://anchor.example/master.m3u8",
        meta(),
        5_000_000,
    )
    .await
    .expect("synthetic mint");
    let payload = store
        .token_get(&token)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(payload.playlist_body.as_deref(), Some("#EXTM3U\n"));
    assert!(
        store
            .by_url_get(&url_sha256_hex("https://anchor.example/master.m3u8"))
            .await
            .expect("index get")
            .is_none()
    );
}
