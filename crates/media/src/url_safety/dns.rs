//! Injectable DNS lookup for the SSRF resolved check.
//!
//! The trait stays in [`bakasync_domain::safety`] with the rest of the pure
//! gate; the production resolver lives here because it does I/O.

use std::net::IpAddr;

pub use bakasync_domain::safety::{DnsLookup, DnsLookupError};

/// Production [`DnsLookup`] over the system resolver (`ToSocketAddrs`, port
/// 443 is only a dial placeholder — no connection is made). Literal IPs
/// never reach this: the SSRF gate checks them synchronously first.
#[derive(Clone, Debug, Default)]
pub struct SystemDns;

impl DnsLookup for SystemDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        use std::net::ToSocketAddrs as _;
        let mut addrs: Vec<IpAddr> = format!("{hostname}:443")
            .to_socket_addrs()
            .map_err(|_| DnsLookupError::Failed(hostname.to_owned()))?
            .map(|sock| sock.ip())
            .collect();
        addrs.sort();
        addrs.dedup();
        if addrs.is_empty() {
            return Err(DnsLookupError::NoAddresses(hostname.to_owned()));
        }
        Ok(addrs)
    }
}
