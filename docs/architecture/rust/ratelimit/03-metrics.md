# Rate-limit rejection counters

Module: `crates/ratelimit/src/metrics.rs`.

Dependencies: `bakawatch_schema::http::{LimitRejections, RateLimitLimits,
RateLimitSnapshot}`, `std::sync::{Arc, atomic::{AtomicU64, Ordering}}`, `axum`
(extract, middleware, response).

`tower-governor` exposes no counters, so each limited route carries an axum
middleware placed **outer** to its governor layer. The middleware increments one
`AtomicU64` per limit name on each 429. `HealthState` snapshots them under
`rateLimit: {limits: {name: {rejected: n}}}`.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `PROXY_IP` | `pub const &str = "proxy_ip"` | Counter name for the per-IP proxy limit. | — |
| `PROXY_TOKEN` | `pub const &str = "proxy_token"` | Counter name for the per-token proxy limit. | — |
| `MEDIA_CHECK` | `pub const &str = "media::check"` | Counter name for the media-check limit. | — |
| `PLAYLIST_PREVIEW` | `pub const &str = "playlist_preview"` | Counter name for the playlist-preview limit (documented as "no route wires it yet"). | — |
| `Counters` | `#[derive(Debug, Default)] struct` (private) | Four `AtomicU64` fields. | — |
| `RateLimitMetrics` | `#[derive(Debug, Clone, Default)] pub struct` | `Arc<Counters>`; clone shares the counters. | — |
| `RateLimitMetrics::new` | `pub fn new() -> Self` | Fresh zeroed counters. | Allocates. |
| `RateLimitMetrics::record_rejected` | `pub fn record_rejected(&self, name: &str)` | `fetch_add(1, Relaxed)` for a known name; unknown names are ignored (a typo must not panic a request path). | Atomic increment. |
| `RateLimitMetrics::rejected` | `pub fn rejected(&self, name: &str) -> u64` | Current value (0 for unknown names). | Atomic load. |
| `RateLimitMetrics::snapshot` | `pub fn snapshot(&self) -> RateLimitSnapshot` | `{limits: {proxyIp: {rejected}, proxyToken: {...}, mediaCheck: {...}, playlistPreview: {...}}}`; all four names always present so the shape is stable. | Four atomic loads. |
| `CountedRejection` | `#[derive(Clone, Copy)] struct` (private) | Response-extension marker (never sent to the client) stamped on a counted 429 so an outer counter skips it. | — |
| `RejectionCounter` | `#[derive(Debug, Clone)] pub struct` | Counting state: `metrics: RateLimitMetrics`, `name: &'static str`. | — |
| `RejectionCounter::new` | `pub fn new(metrics: RateLimitMetrics, name: &'static str) -> Self` | Constructor. | None. |
| `count_rejections` | `pub async fn count_rejections(State(counter): State<RejectionCounter>, req: Request, next: Next) -> Response` | Runs the inner stack; on a `429` without the marker, records `counter.name` and inserts the marker. Install with `.layer(governor).layer(from_fn_with_state(...))` so denials pass through it. | Counter increment; response extension insert. |

Why the marker: the proxy route stacks two governors (per-IP outer, per-token
inner). Without the marker one rejection would increment both counters; with it
the rejection is attributed to the innermost limit only.

Observed discrepancy: the doc comments on `PROXY_IP`/`PROXY_TOKEN` say
"240/min" and "120/min", while the installed quotas are 2400/min and 1200/min
(`crates/ratelimit/src/http.rs`). The counter names are unaffected.

```mermaid
flowchart LR
    req["request"] --> c1["count_rejections proxy_ip"] --> g1["governor proxy_ip 2400/min"] --> c2["count_rejections proxy_token"] --> g2["governor proxy_token 1200/min"] --> h["handler"]
    g1 -.->|"429 passes outward through c1"| c1
    g2 -.->|"429 counted here first"| c2
```
