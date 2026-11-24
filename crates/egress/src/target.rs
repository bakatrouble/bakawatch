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

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::str::FromStr;

    use super::guard_target;
    use crate::guard::{AllowList, DnsLookup, DnsLookupError, UrlSafetyError};

    struct FakeDns(Vec<IpAddr>);

    impl DnsLookup for FakeDns {
        fn lookup(&self, _hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
            Ok(self.0.clone())
        }
    }

    /// Fails every lookup; proves literal IPs never reach the resolver.
    struct PanicDns;

    impl DnsLookup for PanicDns {
        fn lookup(&self, _hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
            panic!("literal IP targets must not be resolved");
        }
    }

    /// Reports a resolver failure for every name.
    struct FailDns;

    impl DnsLookup for FailDns {
        fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
            Err(DnsLookupError::Failed(hostname.to_owned()))
        }
    }

    fn ip(raw: &str) -> IpAddr {
        IpAddr::from_str(raw).unwrap()
    }

    fn allow(entries: &[&str]) -> AllowList {
        AllowList::from_entries(&entries.iter().map(ToString::to_string).collect::<Vec<_>>())
            .unwrap()
    }

    fn private_dns() -> FakeDns {
        FakeDns(vec![ip("192.168.1.20")])
    }

    #[test]
    fn public_hostname_returns_all_checked_addresses() {
        let dns = FakeDns(vec![ip("93.184.216.34"), ip("2606:2800:220:1::1")]);
        let target = guard_target("example.com", &dns, &AllowList::empty()).unwrap();
        assert_eq!(target.host, "example.com");
        assert_eq!(target.addresses, dns.0);
    }

    #[test]
    fn any_blocked_address_refuses_the_whole_hostname() {
        let dns = FakeDns(vec![ip("93.184.216.34"), ip("10.9.9.9")]);
        assert_eq!(
            guard_target("rebind.example", &dns, &AllowList::empty()),
            Err(UrlSafetyError::BlockedIp("10.9.9.9".to_owned()))
        );
        // An IP/CIDR entry covers only the address it names.
        let allowlist = allow(&["10.9.9.9"]);
        assert!(guard_target("rebind.example", &dns, &allowlist).is_ok());
        let narrower = allow(&["10.0.0.0/30"]);
        assert_eq!(
            guard_target("rebind.example", &dns, &narrower),
            Err(UrlSafetyError::BlockedIp("10.9.9.9".to_owned()))
        );
    }

    #[test]
    fn allowlisted_hostname_skips_the_resolved_ip_check() {
        let allowlist = allow(&["jellyfin.lan"]);
        let target = guard_target("JELLYFIN.LAN.", &private_dns(), &allowlist).unwrap();
        assert_eq!(target.host, "jellyfin.lan");
        assert_eq!(target.addresses, vec![ip("192.168.1.20")]);
        // Without the hostname entry the same answer is refused.
        assert_eq!(
            guard_target("jellyfin.lan", &private_dns(), &AllowList::empty()),
            Err(UrlSafetyError::BlockedIp("192.168.1.20".to_owned()))
        );
    }

    #[test]
    fn literal_ip_targets_use_the_same_rule() {
        assert_eq!(
            guard_target("127.0.0.1", &private_dns(), &AllowList::empty()),
            Err(UrlSafetyError::BlockedIp("127.0.0.1".to_owned()))
        );
        assert!(guard_target("127.0.0.1", &private_dns(), &allow(&["127.0.0.1"])).is_ok());
        // The metadata address is never exempt.
        assert_eq!(
            guard_target(
                "169.254.169.254",
                &private_dns(),
                &allow(&["169.254.0.0/30"])
            ),
            Err(UrlSafetyError::BlockedIp("169.254.169.254".to_owned()))
        );
        // The lookup is not consulted for a literal IP.
        assert!(guard_target("93.184.216.34", &PanicDns, &AllowList::empty()).is_ok());
    }

    #[test]
    fn metadata_and_blocked_hostnames_never_pass() {
        for host in [
            "metadata.google.internal",
            "metadata",
            "localhost",
            "jellyfin.local",
        ] {
            assert!(
                matches!(
                    guard_target(host, &private_dns(), &AllowList::empty()),
                    Err(UrlSafetyError::BlockedHostname(_))
                ),
                "{host}"
            );
        }
        // Metadata hostnames are not allowlistable at all.
        assert!(AllowList::from_entries(&["metadata".to_owned()]).is_err());
        // The `.local` suffix is allowlistable as a full hostname.
        assert!(
            guard_target(
                "jellyfin.local",
                &private_dns(),
                &allow(&["jellyfin.local"])
            )
            .is_ok()
        );
        // `localhost` stays refused even when listed.
        assert!(matches!(
            guard_target("localhost", &private_dns(), &allow(&["localhost"])),
            Err(UrlSafetyError::BlockedHostname(_))
        ));
    }

    #[test]
    fn metadata_answer_is_refused_even_for_an_allowlisted_hostname() {
        let metadata = FakeDns(vec![ip("169.254.169.254")]);
        assert_eq!(
            guard_target("internal.example", &metadata, &allow(&["internal.example"])),
            Err(UrlSafetyError::BlockedIp("169.254.169.254".to_owned()))
        );
    }

    #[test]
    fn empty_host_and_failed_lookup_are_errors() {
        assert_eq!(
            guard_target("", &private_dns(), &AllowList::empty()),
            Err(UrlSafetyError::InvalidUrl)
        );
        assert_eq!(
            guard_target("example.com", &FailDns, &AllowList::empty()),
            Err(UrlSafetyError::DnsLookupFailed("example.com".to_owned()))
        );
        assert_eq!(
            guard_target("example.com", &FakeDns(vec![]), &AllowList::empty()),
            Err(UrlSafetyError::DnsLookupFailed("example.com".to_owned()))
        );
        // An allowlisted hostname still needs an address to connect to.
        assert_eq!(
            guard_target("jellyfin.lan", &FakeDns(vec![]), &allow(&["jellyfin.lan"])),
            Err(UrlSafetyError::DnsLookupFailed("jellyfin.lan".to_owned()))
        );
    }
}
