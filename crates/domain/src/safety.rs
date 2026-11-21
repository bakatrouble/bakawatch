//! SSRF guard: `assertPublicHttpUrl` + DNS re-resolve (PLAN §2.7).
//!
//! Moved from `bakasync::media::url_safety` (SYNC-204 step 3): pure parsing,
//! allowlist, and trait-gated DNS checks with no I/O of their own. The
//! production DNS implementation ([`SystemDns`]) resolves over the system
//! resolver only. The monolith re-exports these items from their original
//! `media::url_safety::*` paths, so behaviour is unchanged.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};
use std::str::FromStr;
use std::sync::LazyLock;

use ipnet::IpNet;
use thiserror::Error;
use url::{Host, Url};

/// Cloud metadata endpoint. Always blocked, never allowlistable (PLAN §2.7).
pub const METADATA_IPV4: Ipv4Addr = Ipv4Addr::new(169, 254, 169, 254);

/// CIDRs that are never public routable targets.
const BLOCKED_NETS: &[&str] = &[
    "0.0.0.0/8",
    "10.0.0.0/8",
    "100.64.0.0/10",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "224.0.0.0/4",
    "240.0.0.0/4",
    "::/128",
    "::1/128",
    "fc00::/7",
    "fe80::/10",
    "ff00::/8",
];

static BLOCKED: LazyLock<Vec<IpNet>> = LazyLock::new(|| {
    BLOCKED_NETS
        .iter()
        .filter_map(|net| IpNet::from_str(net).ok())
        .collect()
});

/// Unwrap IPv4-mapped IPv6 (`::ffff:127.0.0.1`) to the inner IPv4 address.
/// Returns the input unchanged otherwise.
#[must_use]
pub fn unwrap_mapped(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => ip,
        },
        IpAddr::V4(_) => ip,
    }
}

/// True for the cloud metadata address, after mapped-unwrap.
#[must_use]
pub fn is_metadata_ip(ip: IpAddr) -> bool {
    unwrap_mapped(ip) == IpAddr::V4(METADATA_IPV4)
}

/// True when the address is private, loopback, link-local, unspecified,
/// multicast, reserved, ULA, or an IPv4-mapped form of any of those.
#[must_use]
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    let unwrapped = unwrap_mapped(ip);
    BLOCKED.iter().any(|net| net.contains(&unwrapped))
}

/// Hostnames that are always rejected, even when allowlisted.
const BLOCKED_HOSTNAMES: &[&str] = &["localhost", "metadata.google.internal", "metadata"];

/// Hostname suffixes that are always rejected unless the full hostname is
/// explicitly allowlisted (mDNS / local resolver search domains).
const BLOCKED_HOSTNAME_SUFFIXES: &[&str] = &[".localhost", ".local"];

/// Metadata hostnames: blocked and rejected from the allowlist itself.
const METADATA_HOSTNAMES: &[&str] = &["metadata.google.internal", "metadata"];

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
/// `std::net::ToSocketAddrs`-style resolution; tests use a fake.
pub trait DnsLookup {
    /// All addresses for `hostname`, or a [`DnsLookupError`].
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError>;
}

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

/// Rejection reasons for [`assert_public_http_url`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum UrlSafetyError {
    /// The input is not a parseable absolute URL.
    #[error("invalid URL")]
    InvalidUrl,
    /// Only `http` and `https` are allowed. Never allowlistable.
    #[error("only http and https URLs are allowed")]
    UnsupportedScheme,
    /// A blocked or metadata hostname.
    #[error("blocked hostname: {0}")]
    BlockedHostname(String),
    /// A private/loopback/link-local/metadata IP (literal or DNS-resolved).
    #[error("blocked IP address: {0}")]
    BlockedIp(String),
    /// DNS resolution failed or returned no addresses.
    #[error("DNS lookup failed for {0}")]
    DnsLookupFailed(String),
}

/// Malformed `PROXY_ALLOW_PRIVATE_HOSTS` entry, reported at startup.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AllowListError {
    /// Entry is empty or has no usable content.
    #[error("allowlist entry #{0} is empty")]
    Empty(usize),
    /// Entry is not a valid hostname, IP, or CIDR.
    #[error("allowlist entry #{0} ({1:?}) is not a valid hostname, IP, or CIDR")]
    Malformed(usize, String),
    /// The metadata address, a CIDR containing it, a /0 catch-all, or a
    /// metadata hostname.
    #[error("allowlist entry #{0} ({1:?}) can never be allowlisted")]
    NeverAllowlisted(usize, String),
}

/// Exemption list for `PROXY_ALLOW_PRIVATE_HOSTS`: hostnames, IPs, CIDRs.
///
/// Exempts ONLY the listed entries from the private/loopback/link-local
/// checks. Scheme, metadata hostnames, and `169.254.169.254` stay blocked.
#[derive(Debug, Default, Clone)]
pub struct AllowList {
    hostnames: HashSet<String>,
    ips: HashSet<IpAddr>,
    nets: Vec<IpNet>,
}

impl AllowList {
    /// Empty list: no exemptions.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Parse raw config entries (already comma-split by clap; do not re-parse
    /// env here). Whitespace-only entries are skipped; anything else malformed
    /// — or never-allowlistable — is an error.
    pub fn from_entries(entries: &[String]) -> Result<Self, AllowListError> {
        let mut allow = Self::default();
        for (index, raw) in entries.iter().enumerate() {
            let entry = raw.trim();
            if entry.is_empty() {
                continue;
            }
            if entry.contains('/') {
                let net = IpNet::from_str(entry)
                    .map_err(|_| AllowListError::Malformed(index, raw.clone()))?;
                if net.contains(&IpAddr::V4(METADATA_IPV4)) || net.prefix_len() == 0 {
                    return Err(AllowListError::NeverAllowlisted(index, raw.clone()));
                }
                allow.nets.push(net);
                continue;
            }
            if let Ok(ip) = IpAddr::from_str(entry) {
                let canonical = unwrap_mapped(ip);
                if is_metadata_ip(canonical) {
                    return Err(AllowListError::NeverAllowlisted(index, raw.clone()));
                }
                allow.ips.insert(canonical);
                continue;
            }
            let host = normalize_hostname(entry);
            if !is_valid_hostname_entry(&host) {
                return Err(AllowListError::Malformed(index, raw.clone()));
            }
            if METADATA_HOSTNAMES.contains(&host.as_str()) {
                return Err(AllowListError::NeverAllowlisted(index, raw.clone()));
            }
            allow.hostnames.insert(host);
        }
        Ok(allow)
    }

    /// True when the normalized hostname is explicitly listed.
    #[must_use]
    pub fn allows_hostname(&self, hostname: &str) -> bool {
        self.hostnames.contains(&normalize_hostname(hostname))
    }

    /// True when the IP (after mapped-unwrap) is listed or inside a CIDR.
    #[must_use]
    pub fn allows_ip(&self, ip: IpAddr) -> bool {
        let canonical = unwrap_mapped(ip);
        self.ips.contains(&canonical) || self.nets.iter().any(|net| net.contains(&canonical))
    }
}

/// Lowercase, strip brackets and trailing FQDN dots (`LOCALHOST.` → `localhost`).
fn normalize_hostname(hostname: &str) -> String {
    let mut host = hostname.trim().trim_matches(['[', ']']).to_lowercase();
    while host.ends_with('.') && host.len() > 1 {
        host.pop();
    }
    host
}

/// Hostname allowlist entries: dot-separated labels of alphanumerics,
/// hyphens, and underscores. Rejects IPs-that-failed-to-parse and URLs.
fn is_valid_hostname_entry(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || host.starts_with('.') {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// Literal-IP check shared by the sync and resolved paths. The metadata
/// address is rejected before the allowlist is consulted.
fn check_literal_ip(ip: IpAddr, allow: &AllowList) -> Result<(), UrlSafetyError> {
    if is_metadata_ip(ip) {
        return Err(UrlSafetyError::BlockedIp(ip.to_string()));
    }
    if is_blocked_ip(ip) && !allow.allows_ip(ip) {
        return Err(UrlSafetyError::BlockedIp(ip.to_string()));
    }
    Ok(())
}

/// Parse, enforce the scheme rule, and return the URL plus normalized host.
fn parse_http_url(raw: &str) -> Result<(Url, String), UrlSafetyError> {
    let url = Url::parse(raw).map_err(|_| UrlSafetyError::InvalidUrl)?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(UrlSafetyError::UnsupportedScheme);
    }
    let host = match url.host_str() {
        Some(host) => normalize_hostname(host),
        None => return Err(UrlSafetyError::InvalidUrl),
    };
    if host.is_empty() {
        return Err(UrlSafetyError::InvalidUrl);
    }
    Ok((url, host))
}

/// Sync check: scheme, hostnames, and literal IPs. No DNS involved.
pub fn assert_public_http_url_with_allowlist(
    raw: &str,
    allow: &AllowList,
) -> Result<Url, UrlSafetyError> {
    let (url, host) = parse_http_url(raw)?;

    if BLOCKED_HOSTNAMES.contains(&host.as_str()) {
        return Err(UrlSafetyError::BlockedHostname(host));
    }
    let suffix_blocked = BLOCKED_HOSTNAME_SUFFIXES
        .iter()
        .any(|suffix| host.ends_with(suffix));
    if suffix_blocked && !allow.allows_hostname(&host) {
        return Err(UrlSafetyError::BlockedHostname(host));
    }

    match url.host() {
        Some(Host::Ipv4(v4)) => check_literal_ip(IpAddr::V4(v4), allow)?,
        Some(Host::Ipv6(v6)) => check_literal_ip(IpAddr::V6(v6), allow)?,
        _ => {}
    }
    Ok(url)
}

/// Sync check with no exemptions.
pub fn assert_public_http_url(raw: &str) -> Result<Url, UrlSafetyError> {
    assert_public_http_url_with_allowlist(raw, &AllowList::empty())
}

/// Sync check plus DNS re-resolution: rejects when any resolved address is
/// blocked. Allowlisted hostnames skip re-resolution; allowlisted IPs/CIDRs
/// exempt resolved addresses. The metadata address is never exempt.
pub fn assert_public_http_url_resolved_with_allowlist(
    raw: &str,
    lookup: &dyn DnsLookup,
    allow: &AllowList,
) -> Result<Url, UrlSafetyError> {
    assert_public_http_url_resolved_with_allowlist_impl(raw, lookup, allow)
}

fn assert_public_http_url_resolved_with_allowlist_impl(
    raw: &str,
    lookup: &dyn DnsLookup,
    allow: &AllowList,
) -> Result<Url, UrlSafetyError> {
    let url = assert_public_http_url_with_allowlist(raw, allow)?;
    let host = normalize_hostname(url.host_str().unwrap_or_default());

    // Literal IPs were already checked; allowlisted hostnames are trusted.
    if IpAddr::from_str(&host).is_ok() || allow.allows_hostname(&host) {
        return Ok(url);
    }

    let addresses = lookup
        .lookup(&host)
        .map_err(|_| UrlSafetyError::DnsLookupFailed(host.clone()))?;
    if addresses.is_empty() {
        return Err(UrlSafetyError::DnsLookupFailed(host));
    }
    for address in addresses {
        check_literal_ip(address, allow)?;
    }
    Ok(url)
}

/// Resolved check with no exemptions.
pub fn assert_public_http_url_resolved(
    raw: &str,
    lookup: &dyn DnsLookup,
) -> Result<Url, UrlSafetyError> {
    assert_public_http_url_resolved_with_allowlist(raw, lookup, &AllowList::empty())
}
