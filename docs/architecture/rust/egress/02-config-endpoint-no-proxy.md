# Egress configuration, endpoint record, and no-proxy matching

Files: `crates/egress/src/config.rs`, `crates/egress/src/endpoint.rs`,
`crates/egress/src/proxy/no_proxy.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `config.rs` | `UpstreamProxy`, `EgressConfig`, `ConfigError`, `DEFAULT_LISTEN` | `thiserror`, `url`, `base64`, `crate::guard::{AllowList, AllowListError}`, `crate::proxy::no_proxy::NoProxy`, `std::net`, `std::str` |
| `endpoint.rs` | process-global egress address | `std::net::SocketAddr`, `std::sync::OnceLock` |
| `proxy/no_proxy.rs` | `MEDIA__NO_PROXY` matcher | `std::collections::HashSet`, `crate::guard::normalize_hostname` |

## `config.rs`

Settings filled from the media args by the binary. `MEDIA__HTTP_PROXY` /
`MEDIA__HTTPS_PROXY` name the upstream proxy the egress forwards its CONNECT
tunnels to; `MEDIA__NO_PROXY` lists direct hosts; `MEDIA__EGRESS_LISTEN` is the
loopback bind address.

| Item | Value / Shape | Purpose |
| --- | --- | --- |
| `DEFAULT_LISTEN` | `"127.0.0.1:0"` | Default bind: loopback, any free port |
| `UpstreamProxy` | `{ authority: String, authorization: Option<String> }`, `Debug, Clone, PartialEq, Eq` | One upstream proxy: `host:port` (bracketed IPv6) and a pre-rendered `Proxy-Authorization` value |
| `ConfigError` | `enum { ListenNotLoopback(String), InvalidUpstream(String), UnsupportedUpstreamScheme(String, String), AllowList(#[from] AllowListError) }` | Startup errors, fail closed |
| `EgressConfig` | `{ listen: SocketAddr, upstream_http: Option<UpstreamProxy>, upstream_https: Option<UpstreamProxy>, no_proxy: NoProxy, allow: AllowList }`, `Debug, Clone` | Validated settings |

| Function | Signature | Rules | Errors |
| --- | --- | --- | --- |
| `UpstreamProxy::parse` | `(raw: &str) -> Result<Option<Self>, ConfigError>` | Empty → `None`. Adds `http://` when no scheme. Parse failure → `InvalidUpstream(redacted)`. A non-`http` scheme → `UnsupportedUpstreamScheme(redacted, scheme)` (the tunnel is a plain HTTP CONNECT; a TLS-wrapped upstream is a different transport). Requires a host and an explicit port. Authority: `v4:port`, `[v6]:port`, `domain:port`. A username produces `Basic base64(user:password)`; no username produces `None` | `InvalidUpstream`, `UnsupportedUpstreamScheme` |
| `basic_authorization` (private) | `(user, password) -> String` | `Basic {base64(user:password)}` | none |
| `redacted` (private) | `(raw) -> String` | Drops everything before the last `@`, replacing it with `***@`; no `@` passes through. Used before a value reaches a log or error | none |
| `EgressConfig::new` | `(listen: &str, http_proxy: Option<&str>, https_proxy: Option<&str>, no_proxy: Option<&str>, allow_entries: &[String]) -> Result<Self, ConfigError>` | Parses the listen address (failure → `ListenNotLoopback` with the raw string) and requires `is_loopback` (else `ListenNotLoopback` with the address); parses both proxies; `NoProxy::parse`; `AllowList::from_entries` | `ListenNotLoopback`, `InvalidUpstream`, `UnsupportedUpstreamScheme`, `AllowList` |
| `EgressConfig::upstream_for` | `(&self, port: u16) -> Option<&UpstreamProxy>` | Port 443 → `https` else `http`; each falls back to the other | none |

`UpstreamProxy::parse` is where an `https://` upstream is rejected at startup
instead of speaking plaintext to a TLS port.

## `endpoint.rs`

Process-global record of the one egress address, so every reqwest client and
the yt-dlp handle can install an explicit proxy to it.

| Item | Shape | Purpose |
| --- | --- | --- |
| `ENDPOINT` (private) | `static OnceLock<SocketAddr>` | The recorded address |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `install` | `(addr: SocketAddr) -> bool` | Records the address. `false` when a **different** address was recorded earlier: clients already built against the first proxy cannot be retargeted, so a second bind is a startup bug, not a silent switch. Re-installing the same address returns `true` | writes the `OnceLock` once | none |
| `address` | `() -> Option<SocketAddr>` | Recorded address, if any | none | none |
| `proxy_url` | `() -> Option<String>` | `http://{addr}` for reqwest/ffmpeg/ffprobe, or `None` when no proxy runs in this process | none | none |

Tests never call `install`; without it, media builders stay direct, keeping
tests on their local listeners.

## `proxy/no_proxy.rs`

`MEDIA__NO_PROXY` host matching for direct egress connections. Matching is
per host, not per port: the egress picks the upstream by target port.

| Item | Shape | Purpose |
| --- | --- | --- |
| `NoProxy` | `{ all: bool, hosts: HashSet<String>, suffixes: Vec<String> }`, `Debug, Clone, Default, PartialEq, Eq` | Parsed list |

| Method | Signature | Rules |
| --- | --- | --- |
| `parse` | `(raw: Option<&str>) -> Self` | Comma-split; blank entries skipped; `*` sets `all`; otherwise strip a `:port`, normalize. An entry starting with `.` adds the suffix `.{rest}` only (subdomains). A bare entry adds both the exact host and the suffix `.{host}` (host and subdomains) |
| `matches` | `(&self, host) -> bool` | `all`, or exact membership, or the normalized host ends with one of the suffixes |

`strip_port` (private): a bracketed IPv6 entry keeps the brackets
(`[::1]:8080` → `[::1]`); an entry with exactly one `:` is split at it; anything
else unchanged.

No side effects, no errors. Empty or malformed entries simply never match.
