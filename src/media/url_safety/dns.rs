//! Injectable DNS lookup for the SSRF resolved check.
//!
//! The trait keeps hostname resolution out of the safety logic so tests use a
//! fake and production passes a real resolver.

use std::net::IpAddr;

use thiserror::Error;

/// DNS failure modes for [`DnsLookup`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DnsLookupError {
    /// The resolver reported a failure for this hostname.
    #[error("DNS lookup failed for {0}")]
    Failed(String),
    /// The resolver returned no addresses.
    #[error("DNS lookup returned no addresses for {0}")]
    NoAddresses(String),
}

/// Resolves a hostname to its A/AAAA addresses. Production uses
/// `std::net::ToSocketAddrs`-style resolution or hickory-dns; tests use a fake.
pub trait DnsLookup {
    /// All addresses for `hostname`, or a [`DnsLookupError`].
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError>;
}
