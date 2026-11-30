# In-process egress proxy

Files: `crates/egress/src/proxy/mod.rs`, `proxy/server.rs`,
`proxy/forward.rs`, `proxy/upstream.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `proxy/mod.rs` | `Proxy` handle, `CONNECT_TIMEOUT`, accept-loop start | `tokio::net::TcpListener`, `tokio::task::JoinHandle`, `crate::config::EgressConfig`, `crate::dns::SystemDns`, `crate::guard::DnsLookup`, `server` |
| `proxy/server.rs` | accept loop, per-connection HTTP/1, CONNECT policy, pinned dial, relay, refusals | `bytes`, `http`, `http-body-util`, `hyper`, `hyper-util`, `tokio` (io/net/time/task), `crate::config::{EgressConfig, UpstreamProxy}`, `crate::guard`, `crate::target`, `proxy::upstream` |
| `proxy/forward.rs` | absolute-form GET/HEAD forwarding, header stripping | `http`, `http-body-util`, `hyper`, `hyper-util`, `crate::config::UpstreamProxy`, `crate::guard::UrlSafetyError`, `crate::target`, `server` (`Policy`, `ProxyBody`, `connect_pinned`, `refusal_for`, `refuse`), `upstream` |
| `proxy/upstream.rs` | CONNECT chaining and absolute-form forwarding to an upstream proxy | `http`, `http-body-util`, `hyper`, `hyper-util`, `thiserror`, `tokio::net::TcpStream`, `crate::config::UpstreamProxy`, `forward::prepare_headers` |

The proxy binds a configured loopback address. HTTPS arrives as `CONNECT`: the
guard checks the target and returns the checked addresses; the proxy either
dials one of them (pinned, never re-resolved) or forwards the CONNECT to the
configured upstream before relaying bytes. Plain HTTP arrives as absolute-form
`GET`/`HEAD` and is forwarded by `forward.rs` after the same guard, direct
only (or chained, see below).

## `proxy/mod.rs`

| Item | Value / Shape | Purpose |
| --- | --- | --- |
| `CONNECT_TIMEOUT` | `5 s` | Budget for one direct TCP connect attempt, per checked address |
| `Proxy` | `{ addr: SocketAddr, task: JoinHandle<()> }` | A running proxy; `Drop` aborts the accept loop |

| Method | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `Proxy::start` | `async (config: EgressConfig) -> io::Result<Self>` | `start_with_dns(config, Arc::new(SystemDns))` | binds, spawns | bind error |
| `Proxy::start_with_dns` | `async (config, dns: Arc<dyn DnsLookup + Send + Sync>) -> io::Result<Self>` | Binds `config.listen`, reads the real local address (port 0 resolves), wraps `server::Policy { config, dns }` in an `Arc`, **spawns `server::accept_loop`**, logs `egress proxy listening` with the address | binds a socket, spawns a task | `EADDRINUSE`, permission, port race |
| `Proxy::local_addr` | `(&self) -> SocketAddr` | Bound address | none | none |
| `Proxy::proxy_url` | `(&self) -> String` | `http://{addr}` for reqwest/yt-dlp | none | none |
| `impl Drop for Proxy::drop` | `drop(&mut self)` | Aborts the accept loop task, so a test or shutting-down process leaves no listener | aborts | none |

## `proxy/server.rs`

| Item | Shape | Purpose |
| --- | --- | --- |
| `ProxyBody` | `BoxBody<Bytes, hyper::Error>` | Refusals are one buffer; forwarded responses stream from the origin |
| `Policy` | `{ config: EgressConfig, dns: Arc<dyn DnsLookup + Send + Sync> }` | Shared policy for one listener; the proxy never resolves on its own |
| `STRIPPED_HEADERS` | in `forward.rs` | Hop-by-hop headers removed before forwarding |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `full` | `(Bytes) -> ProxyBody` | One in-memory body | none | none |
| `accept_loop` | `async (listener: TcpListener, policy: Arc<Policy>)` | Accepts forever; **spawns** one `serve` task per connection (errors logged at debug with the peer); a failed accept logs a warning and sleeps 100 ms | task per connection, timers | never returns |
| `serve` (private) | `async (stream, policy) -> Result<(), hyper::Error>` | `set_nodelay(true)`, hyper HTTP/1 `serve_connection(...).with_upgrades()` with a `service_fn` | socket I/O | hyper errors (logged) |
| `handle` (private) | `async (request, policy) -> Result<Response<ProxyBody>, Infallible>` | Non-CONNECT → `forward::handle`. CONNECT: requires an authority (else 400 "CONNECT requires an authority-form target") and a port (else 400 "CONNECT target must include a port"); `guard_target` (failure → `refusal_for`); `tunnel` | DNS via the guard | `Infallible` |
| `tunnel` (private) | `async (request, policy, target, port) -> Response<ProxyBody>` | `chain_upstream` → `tunnel_via`; else logs `egress CONNECT direct`, `connect_pinned`, **spawns the relay**, answers 200; connect failure → 502 `connect failed: ...` | TCP connect, spawn | response only |
| `chain_upstream` (private) | `(policy, host, port) -> Option<&UpstreamProxy>` | `None` when `no_proxy.matches(host)`; else `config.upstream_for(port)` | none | none |
| `tunnel_via` (private) | `async (request, upstream, host, port) -> Response<ProxyBody>` | `upstream::tunnel`; success → spawn relay + 200; failure → 502 `upstream proxy failed: ...` | TCP to the upstream, spawn | response only |
| `connect_pinned` | `async (addresses: &[IpAddr], port) -> io::Result<TcpStream>` | Tries each checked address in resolver order with `connect_one`; returns the first success, else the last error; empty list → `InvalidInput("no address to connect to")` | TCP connects | last dial error |
| `connect_one` (private) | `async (SocketAddr) -> io::Result<TcpStream>` | One connect under `CONNECT_TIMEOUT`, `set_nodelay(true)` | TCP | `TimedOut` / dial error |
| `attempt_failed` / `attempt_timed_out` (private) | logging + error constructors | debug log per attempt | log | — |
| `spawn_relay` | `(request, target)` | **Spawns** a task: awaits `hyper::upgrade::on(request)`, then `relay`. An upgrade failure is logged at debug | task, byte copy | none |
| `relay` (private) | `async (client, target)` | `tokio::io::copy_bidirectional` until either side closes; logs closed with both byte counts, or the copy error | byte copy | logged |
| `log_tunnel_closed` / `log_tunnel_failed` (private) | logging helpers | debug | log | none |
| `established` (private) | `() -> Response<ProxyBody>` | Empty 200, no body | none | none (builder failure falls back to an empty response) |
| `refusal_for` | `(&UrlSafetyError) -> Response<ProxyBody>` | `BlockedHostname`/`BlockedIp` → 403; `DnsLookupFailed` → 502; `InvalidUrl`/`UnsupportedScheme` → 400 | none | none |
| `refuse` | `(status, message) -> Response<ProxyBody>` | Plain-text refusal with `Connection: close`, body `{message}\n` | none | none |

```mermaid
flowchart TD
  A["client connection"] --> B["hyper http1 + upgrades"]
  B --> C{"method CONNECT?"}
  C -->|"no"| D["forward::handle"]
  C -->|"yes"| E{"authority and port?"}
  E -->|"no"| R1["400 refuse"]
  E -->|"yes"| F["guard_target"]
  F -->|"error"| R2["403 / 502 / 400"]
  F -->|"ok"| G{"no_proxy match?"}
  G -->|"yes"| H["connect_pinned (checked IPs)"]
  G -->|"no"| I{"upstream configured?"}
  I -->|"no"| H
  I -->|"yes"| J["CONNECT to upstream, 200, upgrade"]
  H -->|"ok"| K["200 + spawn_relay"]
  H -->|"fail"| R3["502 refuse"]
  J -->|"ok"| K
  J -->|"fail"| R3
```

## `proxy/forward.rs`

Plain-HTTP forwarding for absolute-form `GET`/`HEAD` (what ffmpeg's
`-http_proxy` sends for `http://` inputs). The target passes the same guard as
a CONNECT target; the request goes over one connection dialed to a checked
address (pinned).

| Item | Value / Shape | Purpose |
| --- | --- | --- |
| `STRIPPED_HEADERS` (private) | `connection`, `keep-alive`, `proxy-connection`, `proxy-authorization`, `te`, `trailer`, `upgrade` | Hop-by-hop and proxy-only headers that must not reach the origin |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `handle` | `async (request, policy) -> Response<ProxyBody>` | `rejection`; requires an authority (else 400 "absolute-form http:// URL required"); default port 80; `guard_target` (failure → `refusal_for`); `chain_upstream` → `forward_via_upstream`; else `forward_direct` | DNS, TCP, HTTP | response only |
| `rejection` (private) | `(&Request) -> Option<Response<ProxyBody>>` | Only GET/HEAD (else 405 "egress accepts CONNECT and absolute-form GET/HEAD only"); scheme `http` accepted, `https` → 400 "https targets use CONNECT", anything else → 400 absolute-form message | none | none |
| `chain_upstream` (private) | `(policy, host, port) -> Option<&UpstreamProxy>` | Same rules as the CONNECT path | none | none |
| `forward_via_upstream` (private) | `async (upstream, request) -> Response<ProxyBody>` | `upstream::forward`; error → 502 `upstream proxy failed: ...` | TCP, HTTP | response only |
| `forward_direct` (private) | `async (request, target, port, authority) -> Response<ProxyBody>` | `connect_pinned` (failure → 502 `connect failed: ...`); hyper client handshake (**spawns the connection driver**); rewrites to origin-form; sends; error → 502 `origin request failed: ...`; response streams back | TCP, HTTP, spawn | response only |
| `origin_form` (private) | `(request, authority) -> Result<Request<Incoming>, UrlSafetyError>` | Replaces the URI with path+query (default `/`), `prepare_headers`, inserts `Host` from the authority when absent | none | `InvalidUrl` |
| `prepare_headers` | `pub(super) (&mut HeaderMap)` | Removes `STRIPPED_HEADERS` and inserts `Connection: close`; shared with the upstream chain | none | none |

```mermaid
sequenceDiagram
  participant C as ffmpeg
  participant P as forward::handle
  participant G as guard_target
  participant O as Origin
  C->>P: GET http://host:port/path
  P->>P: rejection (method, scheme)
  P->>G: host + port
  G-->>P: checked addresses
  alt upstream configured and host not in no_proxy
    P->>O: absolute-form via upstream (upstream resolves)
  else direct
    P->>O: TCP to pinned address, origin-form
  end
  O-->>C: streamed response
```

Chained path note (from the module header): the upstream resolves the name, so
the address pin does not apply there; the guard still resolved the target and
refused blocked names before forwarding. This is the same residual gap as
CONNECT chaining, recorded in `docs/configuration.md`.

## `proxy/upstream.rs`

Chaining to a configured HTTP proxy. Only `http://` upstreams are supported;
`config::UpstreamProxy::parse` rejects `https://` at startup.

| Item | Value / Shape | Purpose |
| --- | --- | --- |
| `UPSTREAM_TIMEOUT` | `5 s` | TCP connect and CONNECT handshake budget |
| `UpstreamError` | `enum { Timeout, Connect(#[source] io::Error), Handshake(String), Request(String), Rejected(StatusCode), Upgrade(String) }` | Reported to the client as 502 |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `tunnel` | `async (upstream, host, port) -> Result<TokioIo<Upgraded>, UpstreamError>` | Connects under `UPSTREAM_TIMEOUT`; hyper client handshake with `Empty` body; drives the connection with `with_upgrades()` in a **spawned task**; sends CONNECT to `authority_form(host, port)` with `Host` and optional `proxy-authorization`; non-2xx → `Rejected`; awaits `hyper::upgrade::on(response)` | TCP, HTTP, spawn | as listed |
| `forward` | `async (upstream, request) -> Result<Response<Incoming>, UpstreamError>` | Connects, handshake, **spawns the driver**; keeps the absolute URI (what an HTTP proxy expects), `prepare_headers`, inserts `Proxy-Authorization` when configured, sends under the timeout | TCP, HTTP, spawn | as listed |
| `authority_form` | `(host, port) -> String` | Brackets an unbracketed IPv6 host (`[::1]:443`), else `host:port` | none | none |

The upstream resolves the target name; the guard's address pin does not apply
on this path.

## Where the egress address comes from

```mermaid
sequenceDiagram
  participant B as binary
  participant E as Proxy::start_with_dns
  participant R as endpoint::install
  participant M as media clients
  B->>E: EgressConfig
  E-->>B: Proxy (bound addr)
  B->>R: install(addr)
  B->>M: build reqwest / YtDlp
  M->>R: proxy_url()
  R-->>M: http://127.0.0.1:PORT
```

The binary starts the proxy once, before any media client or the yt-dlp handle
is built (documented in `endpoint.rs`). Without `install`, clients stay direct.
