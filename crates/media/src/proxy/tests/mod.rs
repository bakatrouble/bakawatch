//! Proxy helper tests with fakes: fake DNS for the mint/HLS modules.
//! Route-level behavior moved to `tests/proxy_router.rs` and
//! `tests/proxy_router_hls.rs` (public route via `oneshot`). No network,
//! no sleeping.

use std::net::IpAddr;

use crate::url_safety::dns::{DnsLookup, DnsLookupError};

pub mod hls;
pub mod mint;

/// Spawned-kevy server for the proxy tests (SYNC-218): tests connect the
/// store's Valkey-backed [`Store`](bakasync_store::valkey::Store) through
/// [`bakasync_store::test_helpers`], never an in-memory map.
#[path = "../../../../../tests/support/kevy_server.rs"]
mod kevy_server;

/// Connect the store's Valkey-backed token store to a fresh spawned kevy
/// server, or `None` (the test skips) when kevy is unavailable.
async fn token_store() -> Option<(kevy_server::KevyServer, bakasync_store::valkey::Store)> {
    let server = kevy_server::KevyServer::try_start()?;
    let store = bakasync_store::test_helpers::connect_store(&server.url())
        .await
        .expect("connect to kevy");
    Some((server, store))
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
