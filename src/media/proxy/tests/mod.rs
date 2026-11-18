//! Proxy helper tests with fakes: fake DNS for the mint/HLS modules.
//! Route-level behavior moved to `tests/proxy_router.rs` and
//! `tests/proxy_router_hls.rs` (public route via `oneshot`). No network,
//! no sleeping.

use std::net::IpAddr;

use crate::media::url_safety::dns::{DnsLookup, DnsLookupError};

pub mod hls;
pub mod mint;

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
