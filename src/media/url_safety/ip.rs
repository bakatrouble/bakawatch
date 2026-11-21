//! IP classification for the SSRF guard.
//!
//! Every range named in PLAN §2.7 is expressed here as an explicit CIDR and
//! matched with the [`ipnet`] crate. IPv4-mapped IPv6 addresses are unwrapped
//! to IPv4 before classification so `::ffff:127.0.0.1` is treated as `127.0.0.1`.

use std::net::{IpAddr, Ipv4Addr};
use std::str::FromStr;
use std::sync::LazyLock;

use ipnet::IpNet;

/// Cloud metadata endpoint. Always blocked, never allowlistable (PLAN §2.7).
pub const METADATA_IPV4: Ipv4Addr = Ipv4Addr::new(169, 254, 169, 254);

/// CIDRs that are never public routable targets. Mirrors the rule list in
/// `url-safety.ts` (`isPrivateOrLocalIpv4` / `isPrivateOrLocalIp`).
const BLOCKED_NETS: &[&str] = &[
    // IPv4: "this network", private (10/8, 172.16/12, 192.168/16),
    // CGNAT shared space, loopback, link-local, multicast, reserved.
    "0.0.0.0/8",
    "10.0.0.0/8",
    "100.64.0.0/10",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "224.0.0.0/4",
    "240.0.0.0/4",
    // IPv6: unspecified, loopback, unique-local, link-local, multicast.
    "::/128",
    "::1/128",
    "fc00::/7",
    "fe80::/10",
    "ff00::/8",
];

static BLOCKED: LazyLock<Vec<IpNet>> = LazyLock::new(|| {
    // Every `BLOCKED_NETS` entry is a reviewed literal that parses: a
    // malformed entry can only come from editing the list above. Dropping it
    // silently would weaken the SSRF gate (fail-open), so the parse is kept
    // total here and pinned by `all_blocked_cidrs_parse` in the test module:
    // a bad literal fails `cargo test`, never production traffic.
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
