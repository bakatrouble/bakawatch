# Problem details and the origin guard

Modules: `crates/api/src/routes/transport/problem.rs`,
`crates/api/src/routes/transport/origin_guard.rs`.

| Module | Dependencies |
| --- | --- |
| `transport/problem.rs` | `axum` (Router, middleware, response), `problemdetails`, `serde::Serialize`, `serde_json::Value` |
| `transport/origin_guard.rs` | `axum` (middleware, `Request`, `State`), `routes::transport::problem::problem_response` |

## `routes/transport/problem.rs` — RFC 9457 bodies

Purpose: one place for every non-2xx body the backend emits. Shape:
`Content-Type: application/problem+json`, `type = bakawatch:problem:<code>`,
`title` = canonical reason phrase, `status` = numeric status, optional `detail`,
and `error` = the same stable code. The only extension member in use is `rooms`
on the account-deletion `400`.

Dependencies: `axum` (Router, middleware, response), `problemdetails`,
`serde::Serialize`, `serde_json::Value`.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `PROBLEM_CONTENT_TYPE` | `pub const &str = "application/problem+json"` | Media type of every problem body. | — |
| `PROBLEM_TYPE_PREFIX` | `pub const &str = "bakawatch:problem:"` | Prefix of the `type` URN. | — |
| `problem_type` | `pub fn problem_type(code: &str) -> String` | Prefix + code, percent-encoding every byte outside `[A-Za-z0-9-._~]`. | None; writes into a `String` (formatting error ignored). |
| `status_code` | `pub fn status_code(status: StatusCode) -> String` | Fallback stable code: canonical reason lowercased with spaces as `_`, or `error` when the status has no reason. | None. |
| `problem_response` | `pub fn problem_response(status: StatusCode, code: &str, detail: Option<&str>) -> Response` | Problem response without extra members or headers. | None. |
| `problem_response_with_headers` | `pub fn problem_response_with_headers(status: StatusCode, code: &str, detail: Option<&str>, headers: &HeaderMap) -> Response` | Problem response carrying extra headers (for example `Retry-After`). | Appends every header; the problem `Content-Type` wins. |
| `problem_response_with_members` | `pub fn problem_response_with_members(status: StatusCode, code: &str, detail: Option<&str>, members: &[(&str, Value)], headers: &HeaderMap) -> Response` | Adds extension members. Member names `type`, `title`, `status`, `detail`, `error` are ignored. | As above. |
| `problem_response_typed` | `pub fn problem_response_typed<T: Serialize>(status: StatusCode, body: &T, headers: &HeaderMap) -> Response` | Builds the body from a typed struct: each top-level member of the serialized JSON object becomes a problem member. Non-object shapes fall back to a bodiless problem. | Serialization failure silently drops members (comment: callers never produce another shape). |
| `problem_response_from_problem` | `fn problem_response_from_problem(problem: Problem, headers: &HeaderMap) -> Response` (private) | Sets the problem `Content-Type` and appends the passed headers except `content-type`. | None. |
| `problem_for_status` | `pub fn problem_for_status(status: StatusCode) -> Response` | Problem whose code is `status_code(status)` and with no detail. Used by the `/api` 404 fallback, thumbnails 404, OTLP 413. | None. |
| `is_problem` | `fn is_problem(headers: &HeaderMap) -> bool` (private) | Whether the response already carries a problem `Content-Type`. | None. |
| `normalize_error_response` | `pub fn normalize_error_response(response: Response) -> Response` | Rewrites a 4xx/5xx that is not already a problem into one: keeps status and headers (drops `content-type`, `content-length`, `content-encoding`, `transfer-encoding`), drops the body, uses `status_code`. Success and redirect responses pass through. | None. |
| `PROBLEM_EXEMPT_PATHS` | `pub const &[&str] = &["/api/health", "/api/ready"]` | Paths whose 503 body is a status report, not an error envelope. | — |
| `with_problem_layer` | `pub fn with_problem_layer(router: Router) -> Router` | Wraps a router in `problem_normalizer` with the exemption list as state. Applied once by `src/app.rs:build_app` over the whole assembled router (API, WS, OTLP, SPA), not by `surface`. | None. |
| `problem_normalizer` | `pub async fn problem_normalizer(State(exempt): State<&'static [&'static str]>, request: Request, next: Next) -> Response` | Middleware: runs the inner stack, then normalizes errors. Skips `HEAD` (bodiless answers) and exempt paths. | Runs `normalize_error_response` on non-skipped responses. |

## `routes/transport/origin_guard.rs` — CSRF origin guard

Purpose: reject cross-origin state-changing requests (`POST`, `PUT`, `PATCH`,
`DELETE`) whose `Origin` (else `Referer`) names a different origin than
`PUBLIC_DOMAIN`. Cookie-authenticated browsers attach `SameSite=Lax` cookies to
top-level navigations, which is the attack this blocks. Non-browser clients send
neither header and are allowed. The guard is off when `PUBLIC_DOMAIN` is unset.

Dependencies: `axum` (middleware, `Request`, `State`), `transport::problem::problem_response`.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `is_checked` | `fn is_checked(method: &Method) -> bool` (private) | True for `POST`/`PUT`/`PATCH`/`DELETE`. | None. |
| `is_exempt` | `fn is_exempt(path: &str) -> bool` (private) | Exempt paths: `/api/ws` and anything under `/api/otlp/`. | None. |
| `origin_of` | `fn origin_of(value: &str) -> Option<String>` (private) | Normalizes `scheme://authority` (lowercased, trailing `:` trimmed) from an `Origin` value or a `Referer` URL; `None` when unusable. | None. |
| `expected_origin` | `pub fn expected_origin(public_domain: Option<&str>) -> Option<String>` | Configured value → expected origin. Schemeless value becomes `https://<authority>`; an explicit scheme is honoured; unset/blank/unusable → `None` (guard off). | None. |
| `log_guard_enabled` | `fn log_guard_enabled(origin: &str)` (private) | `tracing::info!` that the guard is on, with the origin. | Log line. |
| `log_guard_disabled` | `fn log_guard_disabled()` (private) | `tracing::info!` that the guard is off (local development). | Log line. |
| `OriginGuard` | `#[derive(Debug, Clone)] pub struct` | State: `expected: Option<String>` (private). | — |
| `OriginGuard::from_public_domain` | `pub fn from_public_domain(public_domain: Option<&str>) -> Self` | Builds the state and logs once whether the guard is on. | Startup log line. |
| `OriginGuard::expected` | `pub fn expected(&self) -> Option<&str>` | The enforced origin, when on. | None. |
| `forbidden` | `fn forbidden() -> Response` (private) | 403 problem `forbidden`, detail `cross-origin request rejected`. | None. |
| `header_matches` | `fn header_matches(req: &Request, header: &str, expected: &str) -> Option<bool>` (private) | `None` when the header is absent/blank/unreadable, else whether its origin equals `expected`. | None. |
| `guard_middleware` | `pub async fn guard_middleware(State(guard): State<OriginGuard>, req: Request, next: Next) -> Response` | Passes through when the guard is off, the method is unchecked, or the path is exempt. Otherwise checks `Origin` then `Referer`: absent or matching → next; present and different → 403. | None beyond the response. |

```mermaid
flowchart TD
    A["request"] --> B{"guard on?"}
    B -- no --> Z["next"]
    B -- yes --> C{"POST/PUT/PATCH/DELETE?"}
    C -- no --> Z
    C -- yes --> D{"path exempt?"}
    D -- yes --> Z
    D -- no --> E{"Origin header?"}
    E -- absent --> F{"Referer header?"}
    E -- present --> G{"matches expected?"}
    G -- yes --> Z
    G -- no --> H["403 forbidden"]
    F -- absent --> Z
    F -- present --> I{"matches expected?"}
    I -- yes --> Z
    I -- no --> H
```
