//! Proxy helper tests with fakes: fake DNS for the mint/HLS modules.
//! Route-level behavior moved to `tests/proxy_router.rs` and
//! `tests/proxy_router_hls.rs` (public route via `oneshot`). No network,
//! no sleeping.

use std::net::IpAddr;

use crate::url_safety::guard::{DnsLookup, DnsLookupError};
use bakawatch_store::Store;
use bakawatch_store::store::TokensRepo;
use bakawatch_store::test_helpers::{LiveValkey, live_sql, live_valkey};

pub mod hls;
pub mod mint;

/// A fresh live Valkey keyspace (raw commands for TTL fixtures) and the
/// token repo on it.
async fn token_repo() -> (LiveValkey, TokensRepo) {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    let tokens = Store::from_parts(valkey.store.clone(), sql).tokens;
    (valkey, tokens)
}

#[derive(Clone, Default)]
struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        match hostname {
            "cdn.example" | "anchor.example" => Ok(vec!["93.184.216.34".parse().unwrap()]),
            _ => Err(DnsLookupError::Failed(hostname.to_owned())),
        }
    }
}
