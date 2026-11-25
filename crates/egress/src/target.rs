//! The SSRF guard applied to one CONNECT target.
//!
//! [`guard_target`] returns the addresses the proxy may dial, and the proxy
//! pins its connection to one of them: the name is never resolved again, so a
//! hostile DNS cannot answer the guard and the connect differently.
//!
//! Policy (one rule for hostnames and literal IPs):
//!
//! * a hostname on `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS` skips the resolved-IP
//!   check, but is still resolved because the connection needs an address;
//! * any other hostname is refused when ANY resolved address is blocked,
//!   unless an IP/CIDR allowlist entry covers that address;
//! * metadata addresses and metadata hostnames are refused unconditionally,
//!   allowlist or not.

use std::net::IpAddr;
use std::str::FromStr;

use crate::guard::{
    AllowList, DnsLookup, UrlSafetyError, check_hostname, check_ip, is_metadata_ip,
    normalize_hostname,
};

/// A target that passed the guard: the normalized host and the checked
/// addresses the proxy may dial, in resolver order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardedTarget {
    /// Normalized target host (lowercase, no brackets or trailing dot).
    pub host: String,
    /// Addresses that passed the guard. Never empty.
    pub addresses: Vec<IpAddr>,
}

/// Guard a CONNECT target host and resolve it through `lookup`.
///
/// # Errors
///
/// [`UrlSafetyError::InvalidUrl`] for an empty host,
/// [`UrlSafetyError::BlockedHostname`] for an always-blocked or suffix-blocked
/// name, [`UrlSafetyError::BlockedIp`] for a blocked literal or resolved
/// address, and [`UrlSafetyError::DnsLookupFailed`] when resolution fails or
/// returns nothing. An allowlisted hostname still needs an address, so a
/// failed lookup is an error for it too.
pub fn guard_target(
    host: &str,
    lookup: &dyn DnsLookup,
    allow: &AllowList,
) -> Result<GuardedTarget, UrlSafetyError> {
    let host = normalize_hostname(host);
    if host.is_empty() {
        return Err(UrlSafetyError::InvalidUrl);
    }
    check_hostname(&host, allow)?;

    if let Ok(ip) = IpAddr::from_str(&host) {
        check_ip(ip, allow)?;
        return Ok(GuardedTarget {
            host,
            addresses: vec![ip],
        });
    }

    let addresses = lookup
        .lookup(&host)
        .map_err(|_| UrlSafetyError::DnsLookupFailed(host.clone()))?;
    if addresses.is_empty() {
        return Err(UrlSafetyError::DnsLookupFailed(host));
    }
    // The metadata address is never usable, not even for an allowlisted
    // hostname: the connection needs a real address, so the answer is known.
    for address in &addresses {
        if is_metadata_ip(*address) {
            return Err(UrlSafetyError::BlockedIp(address.to_string()));
        }
    }
    if !allow.allows_hostname(&host) {
        for address in &addresses {
            check_ip(*address, allow)?;
        }
    }
    Ok(GuardedTarget { host, addresses })
}
