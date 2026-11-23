//! Mint, URL dedupe, sliding TTL, and synthetic-playlist tests.

use crate::proxy::mint::MintError;
use crate::proxy::mint::{mint_or_reuse, mint_synthetic_playlist};
use crate::url_safety::guard::AllowList;
use crate::url_safety::guard::{DnsLookup, DnsLookupError};
use bakawatch_store::tokens::TokenStore;
use bakawatch_store::tokens::{MintMeta, url_sha256_hex};
use bakawatch_store::valkey::conn::MEDIA_PROXY_TTL_SECS;
use bakawatch_store::valkey::keys;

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
#[allow(clippy::cast_possible_wrap)] // TTL const is week-scale; `as` cannot wrap.
async fn mint_stores_payload_with_ttl() {
    let Some((_server, store)) = super::token_store().await else {
        return;
    };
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
    // No fake clock on the store backend: the TTL read back is real, so it
    // holds the full window (minus a small scheduling allowance).
    let ttl = store
        .ttl(&keys::media_proxy(&token))
        .await
        .expect("TTL reads")
        .expect("token key has a TTL");
    assert!(
        ttl <= MEDIA_PROXY_TTL_SECS as i64 && ttl >= MEDIA_PROXY_TTL_SECS as i64 - 60,
        "fresh mint carries the full sliding TTL, got {ttl}"
    );
}

#[tokio::test]
#[allow(clippy::cast_possible_wrap)] // TTL const is week-scale; `as` cannot wrap.
async fn mint_dedupes_by_url_and_upgrades_meta() {
    let Some((_server, store)) = super::token_store().await else {
        return;
    };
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
    // Stand in for elapsed time: shrink the TTLs, so the second mint's
    // sliding refresh is observable on a real (clockless) backend.
    store
        .touch(&keys::media_proxy(&first), 100)
        .await
        .expect("shrink token TTL");
    store
        .touch(
            &keys::media_proxy_by_url(&url_sha256_hex("https://cdn.example/v.mp4")),
            100,
        )
        .await
        .expect("shrink index TTL");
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
    // Sliding TTL: refreshed back to the full window, not stuck shrunken.
    let ttl = store
        .ttl(&keys::media_proxy(&first))
        .await
        .expect("TTL reads")
        .expect("token key has a TTL");
    assert!(
        ttl <= MEDIA_PROXY_TTL_SECS as i64 && ttl >= MEDIA_PROXY_TTL_SECS as i64 - 60,
        "second mint slides the TTL back to full, got {ttl}"
    );
}

#[tokio::test]
async fn mint_recovers_from_dangling_by_url_index() {
    let Some((_server, store)) = super::token_store().await else {
        return;
    };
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
    let Some((_server, store)) = super::token_store().await else {
        return;
    };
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
    let Some((_server, store)) = super::token_store().await else {
        return;
    };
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
