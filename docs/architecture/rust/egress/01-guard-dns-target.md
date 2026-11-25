# SSRF guard, production DNS, CONNECT-target guard

Files: `crates/egress/src/guard.rs`, `crates/egress/src/dns.rs`,
`crates/egress/src/target.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `guard.rs` | blocked nets/hostnames, `AllowList`, `DnsLookup` trait, URL entry points and their errors | `ipnet`, `thiserror`, `url`, `std::net`, `std::sync::LazyLock` |
| `dns.rs` | production resolver | `crate::guard::{DnsLookup, DnsLookupError}`, `std::net::ToSocketAddrs` |
| `target.rs` | `GuardedTarget`, `guard_target` | `crate::guard::{AllowList, DnsLookup, UrlSafetyError, check_hostname, check_ip, is_metadata_ip, normalize_hostname}`, `std::net`, `std::str` |

## `guard.rs`

Pure parsing, allowlist and trait-gated DNS checks. No I/O of its own: DNS
arrives through the `DnsLookup` trait.

### Constants and statics

| Item | Value | Purpose |
| --- | --- | --- |
| `METADATA_IPV4` | `169.254.169.254` | Cloud metadata endpoint; blocked unconditionally |
| `BLOCKED_NETS` (private) | 14 CIDRs (see the README safety list) | Never public routable targets |
| `BLOCKED` (private) | `LazyLock<Vec<IpNet>>` | Parsed block list; malformed entries are skipped |
| `BLOCKED_HOSTNAMES` (private) | `localhost`, `metadata.google.internal`, `metadata` | Always rejected, even if allowlisted |
| `BLOCKED_HOSTNAME_SUFFIXES` (private) | `.localhost`, `.local` | Rejected unless the full hostname is explicitly allowlisted |
| `METADATA_HOSTNAMES` (private) | `metadata.google.internal`, `metadata` | Also rejected from the allowlist itself |

### IP functions

| Function | Signature | Rules |
| --- | --- | --- |
| `unwrap_mapped` | `(IpAddr) -> IpAddr` | `::ffff:a.b.c.d` → the inner IPv4; anything else unchanged |
| `is_metadata_ip` | `(IpAddr) -> bool` | Equal to `METADATA_IPV4` after unmapping |
| `is_blocked_ip` | `(IpAddr) -> bool` | After unmapping, inside any `BLOCKED` net (private, loopback, link-local, unspecified, multicast, reserved, ULA) |

No side effects, no errors.

### Errors and traits

| Item | Shape | Notes |
| --- | --- | --- |
| `DnsLookupError` | `enum { Failed(String), NoAddresses(String) }` | Messages `DNS lookup failed for {0}`, `DNS lookup returned no addresses for {0}` |
| `trait DnsLookup` | `fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError>` | Synchronous; production impl `dns::SystemDns`, tests use a fake |
| `UrlSafetyError` | `enum { InvalidUrl, UnsupportedScheme, BlockedHostname(String), BlockedIp(String), DnsLookupFailed(String) }` | `invalid URL`, `only http and https URLs are allowed`, `blocked hostname: {0}`, `blocked IP address: {0}`, `DNS lookup failed for {0}` |
| `AllowListError` | `enum { Empty(usize), Malformed(usize, String), NeverAllowlisted(usize, String) }` | Startup errors; `Empty` is declared but `from_entries` skips blank entries instead of raising it |

### `AllowList`

`struct { hostnames: HashSet<String>, ips: HashSet<IpAddr>, nets: Vec<IpNet> }`,
`Debug, Default, Clone`. Exempts only the listed entries from the private/
loopback/link-local checks.

| Method | Signature | Purpose | Errors |
| --- | --- | --- | --- |
| `empty` | `() -> Self` | No exemptions | none |
| `from_entries` | `(entries: &[String]) -> Result<Self, AllowListError>` | Whitespace-only entries skipped. With `/`: parsed as `IpNet` (malformed → `Malformed`), rejected as `NeverAllowlisted` when it contains the metadata IP or has prefix length 0. As an IP: unmapped and stored; metadata IP → `NeverAllowlisted`. Otherwise normalized as a hostname; invalid label shape → `Malformed`; metadata hostname → `NeverAllowlisted` | as listed |
| `allows_hostname` | `(&self, hostname) -> bool` | Normalized exact membership | none |
| `allows_ip` | `(&self, ip) -> bool` | Unmapped exact membership, or inside a listed CIDR | none |

`from_entries` documents that clap has already comma-split the setting; the
function does not re-parse env text.

### Hostname helpers

| Function | Signature | Rules |
| --- | --- | --- |
| `normalize_hostname` | `(hostname) -> String` | Trim, strip `[`/`]`, lowercase, strip trailing FQDN dots (keeping at least one char) |
| `is_valid_hostname_entry` (private) | `(host) -> bool` | Non-empty, ≤253 chars, no leading dot; every dot-separated label non-empty, ≤63 chars, only ASCII alphanumerics, `-`, `_` |
| `check_hostname` | `(host, allow) -> Result<(), UrlSafetyError>` | Normalizes; `BLOCKED_HOSTNAMES` → `BlockedHostname`; a blocked suffix without an exact allowlist entry → `BlockedHostname` |
| `check_ip` | `(ip, allow) -> Result<(), UrlSafetyError>` | Metadata first (always `BlockedIp`); then a blocked address not covered by the allowlist → `BlockedIp` |

### URL checks

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `parse_http_url` (private) | `(raw) -> Result<(Url, String), UrlSafetyError>` | Parse; require `http`/`https`; normalize the host; empty host → `InvalidUrl` | none | `InvalidUrl`, `UnsupportedScheme` |
| `assert_public_http_url_with_allowlist` | `(raw, allow) -> Result<Url, UrlSafetyError>` | Parse + `check_hostname`; a literal IPv4/IPv6 host goes through `check_ip` | none | as above |
| `assert_public_http_url` | `(raw) -> Result<Url, UrlSafetyError>` | Same with an empty allowlist | none | as above |
| `assert_public_http_url_resolved_with_allowlist` | `(raw, lookup: &dyn DnsLookup, allow) -> Result<Url, UrlSafetyError>` | The sync check, then: a literal IP or an allowlisted hostname skips re-resolution; otherwise `lookup.lookup(host)` (error or empty → `DnsLookupFailed`), then `check_ip` on **every** address; one blocked address rejects the URL | DNS lookup | `DnsLookupFailed`, `BlockedIp` |
| `assert_public_http_url_resolved_with_allowlist_impl` (private) | same arguments | Implementation of the above | as above | as above |
| `assert_public_http_url_resolved` | `(raw, lookup) -> Result<Url, UrlSafetyError>` | Same with an empty allowlist | DNS | as above |

These functions never follow redirects and never connect; they only parse and
resolve.

## `dns.rs`

| Item | Shape | Purpose |
| --- | --- | --- |
| `SystemDns` | unit struct, `Clone, Debug, Default` | Production resolver over `std::net::ToSocketAddrs` |
| `impl DnsLookup for SystemDns::lookup` | `(&self, hostname) -> Result<Vec<IpAddr>, DnsLookupError>` | Resolves `"{hostname}:443"` (the port is only a dial placeholder; no connection is made), sorts and dedups the addresses. Failure → `Failed`, empty → `NoAddresses` |

Side effects: a blocking system resolver call (the trait is synchronous; callers
run it inside async code directly). Literal IPs never reach this: the guard
checks them first.

## `target.rs`

Applies the guard to one CONNECT target and returns the addresses the proxy may
dial. The proxy then pins its connection to one of them, so the name is never
resolved again.

| Item | Shape | Purpose |
| --- | --- | --- |
| `GuardedTarget` | `{ host: String, addresses: Vec<IpAddr> }`, `Debug, Clone, PartialEq, Eq` | Normalized host and checked addresses (never empty, resolver order) |

```rust
pub fn guard_target(host: &str, lookup: &dyn DnsLookup, allow: &AllowList)
    -> Result<GuardedTarget, UrlSafetyError>
```

Rules:

1. Normalize; empty → `InvalidUrl`.
2. `check_hostname`.
3. Literal IP: `check_ip`, return `{ host, addresses: vec![ip] }`.
4. Lookup (failure or empty → `DnsLookupFailed`).
5. Metadata address among the answers → `BlockedIp` **unconditionally**, even
   for an allowlisted hostname (the connection needs a real address, so the
   answer is known).
6. Unless the hostname is allowlisted, `check_ip` every address; one blocked
   address rejects the target.
7. Return host + all checked addresses.

An allowlisted hostname skips the resolved-IP check but is still resolved (the
connection needs an address); a failed lookup is an error for it too.

Side effects: DNS lookup only. Errors: `InvalidUrl`, `BlockedHostname`,
`BlockedIp`, `DnsLookupFailed`.
