# `bakawatch-egress` architecture

`crates/egress` is the egress boundary: the SSRF guard and the in-process HTTP
CONNECT proxy that every server-side media fetch passes through.

Package `bakawatch-egress`, edition 2024. Dependencies: `base64`, `bytes`,
`http`, `http-body-util`, `hyper`, `hyper-util`, `ipnet`, `thiserror`, `tokio`,
`tracing`, `url`. No `unsafe`; workspace lint policy applies.

Why it exists: ambient `HTTP_PROXY`/`NO_PROXY` variables must not decide where
media traffic goes, and private/metadata addresses must be refused with one
policy for both URL checks (resolver, captions, thumbnails) and CONNECT
tunnels (yt-dlp, reqwest through the proxy).

## Module tree

```
crates/egress/src/
├── lib.rs
├── guard.rs      SSRF policy: parsing, allowlist, IP/hostname checks, DNS-gated entry points
├── dns.rs        production resolver (SystemDns)
├── target.rs     CONNECT-target guard returning pinned addresses
├── endpoint.rs   process-global record of the bound egress address
├── config.rs     EgressConfig, UpstreamProxy, no-proxy list, allowlist
└── proxy/
    ├── mod.rs    Proxy handle, accept loop start, CONNECT_TIMEOUT
    ├── server.rs accept loop, per-connection HTTP/1, CONNECT dispatch, relay
    ├── forward.rs absolute-form plain HTTP forwarding
    ├── upstream.rs upstream proxy chaining (CONNECT + forward)
    └── no_proxy.rs MEDIA__NO_PROXY matching
```

`lib.rs` declares exactly those modules (`config`, `dns`, `endpoint`, `guard`,
`proxy`, `target`). `proxy/no_proxy.rs`, `proxy/server.rs`, `proxy/forward.rs`
and `proxy/upstream.rs` are submodules of `proxy`.

## Dependency graph (internal)

```mermaid
graph TD
  lib["lib.rs"]
  guard["guard.rs"]
  dns["dns.rs"]
  target["target.rs"]
  endpoint["endpoint.rs"]
  config["config.rs"]
  pmod["proxy/mod.rs"]
  server["proxy/server.rs"]
  forward["proxy/forward.rs"]
  up["proxy/upstream.rs"]
  nop["proxy/no_proxy.rs"]
  lib --> guard
  lib --> config
  lib --> proxy
  dns --> guard
  target --> guard
  config --> guard
  config --> nop
  pmod --> config
  pmod --> dns
  pmod --> server
  server --> guard
  server --> target
  server --> up
  server --> config
  forward --> guard
  forward --> target
  forward --> server
  forward --> up
  up --> config
```

No module depends on `bakawatch-media`; `media` depends on this crate.

## Safety checks at a glance

Two entry points share one policy:

* URL check (`guard::assert_public_http_url*`) — used by the resolver, CORS
  probe, thumbnail, duration, mint, and the proxy's per-request re-check.
* CONNECT/plain-HTTP target check (`target::guard_target`) — used by the proxy
  for every tunnel and forwarded request. It returns the checked addresses the
  proxy pins its connection to, so the name is never resolved a second time.

```mermaid
flowchart TD
  A["raw URL / CONNECT host"] --> B{"absolute http(s) URL? / host non-empty?"}
  B -->|"no"| E1["InvalidUrl or UnsupportedScheme"]
  B -->|"yes"| C{"hostname blocked?"}
  C -->|"localhost / metadata / .local not listed"| E2["BlockedHostname"]
  C -->|"ok"| D{"literal IP?"}
  D -->|"yes"| F{"metadata or blocked net?"}
  F -->|"metadata"| E3["BlockedIp"]
  F -->|"blocked and not allowlisted"| E3
  F -->|"ok"| OK["accept"]
  D -->|"no"| G{"hostname allowlisted?"}
  G -->|"yes"| OK
  G -->|"no"| H["DNS lookup"]
  H -->|"failure or empty"| E4["DnsLookupFailed"]
  H --> I{"any address metadata or blocked?"}
  I -->|"yes, unless IP/CIDR allowlisted"| E3
  I -->|"no"| OK
```

Policy constants:

* Always blocked: cloud metadata `169.254.169.254` (never allowlistable).
* Blocked CIDRs: `0.0.0.0/8`, `10.0.0.0/8`, `100.64.0.0/10`, `127.0.0.0/8`,
  `169.254.0.0/16`, `172.16.0.0/12`, `192.168.0.0/16`, `224.0.0.0/4`,
  `240.0.0.0/4`, `::/128`, `::1/128`, `fc00::/7`, `fe80::/10`, `ff00::/8`.
* IPv4-mapped IPv6 is unwrapped before every check.
* Always blocked hostnames: `localhost`, `metadata.google.internal`,
  `metadata`. Suffix-blocked unless the full name is allowlisted: `.localhost`,
  `.local`.
* Only `http` and `https` schemes; never allowlistable.
* `PROXY_ALLOW_PRIVATE_HOSTS` exempts only the listed private/loopback/
  link-local checks; scheme, metadata hostnames and the metadata IP stay
  blocked. A CIDR containing the metadata IP or a `/0` net is rejected at
  startup.

## Documents

| File | Contents |
| --- | --- |
| [01-guard-dns-target.md](01-guard-dns-target.md) | `guard.rs` (policy, allowlist, URL checks), `dns.rs`, `target.rs` |
| [02-config-endpoint-no-proxy.md](02-config-endpoint-no-proxy.md) | `EgressConfig`, `UpstreamProxy`, endpoint record, `NoProxy` matching |
| [03-proxy.md](03-proxy.md) | Proxy handle, accept loop, CONNECT tunneling, plain-HTTP forwarding, upstream chaining |

Related existing docs: [configuration](../../../configuration.md) (records the
upstream-chaining residual gap), [crate-dependencies](../../../crate-dependencies.md).

## Workers seen

- `crates/egress/src/proxy/mod.rs` → `Proxy::start_with_dns` (`tokio::spawn`
  of `server::accept_loop`; aborted by `Drop for Proxy`).
- `crates/egress/src/proxy/server.rs` → `accept_loop` (one spawned task per
  accepted connection running `serve`).
- `crates/egress/src/proxy/server.rs` → `spawn_relay` (one spawned task per
  established tunnel copying bytes in both directions).
- `crates/egress/src/proxy/forward.rs` → `forward_direct` (spawns the hyper
  origin-connection driver task).
- `crates/egress/src/proxy/upstream.rs` → `tunnel` and `forward` (spawn the
  hyper connection driver for the upstream proxy).
- `crates/egress/src/proxy/server.rs` → `accept_loop` sleep-on-error
  (`tokio::time::sleep(100 ms)` after a failed accept).

No interval timers or periodic tasks exist in this crate.
