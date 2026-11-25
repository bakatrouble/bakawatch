# Root: SPA, embedded documents, shutdown, error, lib

Modules: `src/web.rs`, `src/openapi.rs`, `src/shutdown.rs`, `src/error.rs`,
`src/lib.rs`.

| Module | Dependencies |
| --- | --- |
| `web.rs` | `rust-embed`, `axum`, `axum-vite-spa-bundle` |
| `openapi.rs` | `axum` |
| `shutdown.rs` | `tokio::signal` (+ `tokio::signal::unix` on unix) |
| `error.rs` | `thiserror`, `crate::config::ConfigError`, `bakawatch_store::valkey::StoreError` |
| `lib.rs` | none (module declarations) |

## `web.rs` — SPA router

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `WebDist` | `#[derive(Clone, Copy, rust_embed::Embed)] #[folder = "web/dist/"] pub struct` | Embedded production bundle. Each compressible asset also carries a `<path>.gz` sibling written by the root `build.rs`; the bundle serves the gzip variant when the client's `Accept-Encoding` lists `gzip`. | Embeds files at compile time. |
| `spa_router` | `pub fn spa_router<S>() -> axum::Router<S> where S: Clone + Send + Sync + 'static` | `axum_vite_spa_bundle::spa_router(SpaConfig::new(WebDist, "WEB_DEV_URL", "http://127.0.0.1:5173", ["/api/"]))`: release serves the embedded bundle with an `index.html` fallback (200); debug reverse-proxies the Vite dev server named by `WEB_DEV_URL` (trailing `/` trimmed). `/api/` paths are excluded so unknown API paths stay 404. | Reads `WEB_DEV_URL` in debug builds; serves files or proxies. |

Merged last in `build_app` so every API route keeps priority.

## `openapi.rs` — embedded API documents

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `http_api_root` | `fn http_api_root() {}` (`#[allow(dead_code)]`) | Anchor for the `@openapi` doc comment: OpenAPI 3.1, title `bakawatch`, version from the `{{CARGO_PKG_VERSION}}` placeholder, and the `sessionCookie` security scheme (`apiKey`, `in: cookie`, `name: bakawatch_session`). Never called. | None. |
| `OPENAPI_YAML` | `const &str = include_str!("docs/openapi.yaml")` | Committed document generated at build time by `oas-forge` from the handler annotations (`.scope("http")`, so AsyncAPI channel blocks stay out). | Compile-time embed. |
| `ASYNCAPI_YAML` | `const &str = include_str!("docs/asyncapi.yaml")` | Committed AsyncAPI document (WS channels). | Compile-time embed. |
| `openapi_yaml` | `async fn openapi_yaml() -> Response` (private) | `200 application/yaml` with `OPENAPI_YAML`. | None. |
| `asyncapi_yaml` | `async fn asyncapi_yaml() -> Response` (private) | `200 application/yaml` with `ASYNCAPI_YAML`. | None. |
| `router` | `pub fn router() -> Router` | `/openapi.yaml` GET and `/asyncapi.yaml` GET; merged into the `/api` nest by the binary, so the public paths are `/api/openapi.yaml` and `/api/asyncapi.yaml`. | None. |

The generation itself lives in the root `build.rs` (outside this file set).
Error bodies in the document are the real `ProblemBody` shapes, referenced as
`application/problem+json`.

## `shutdown.rs` — shutdown signal

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `wait_for_shutdown_signal` | `pub async fn wait_for_shutdown_signal()` | Resolves on the first of SIGTERM (unix) or Ctrl-C. If the SIGTERM handler cannot be installed (restricted sandbox, fd exhaustion) it logs a warning and listens for Ctrl-C only instead of failing the server. Non-unix listens for Ctrl-C. | Registers signal handlers; awaits. No return value; never errors. |

SIGTERM matters because containers stop without a terminal: a Ctrl-C-only
listener would hang past the orchestrator's kill grace period.

## `error.rs` — crate-wide error

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `Error` | `#[derive(Debug, thiserror::Error)] pub enum` | `Config(#[from] crate::config::ConfigError)` and `Store(#[from] bakawatch_store::valkey::StoreError)`, both `#[error(transparent)]`. Folds the module-level typed errors so handlers and `main` deal with one type. | — |

## `lib.rs`

Module declarations: `cli`, `config`, `error`, `openapi`, `shutdown`, `web`.
No items. The doc comment records that integration tests and the binary use the
split crates directly, and that the library target remains for `web`,
`openapi`, `error`, `shutdown`, `cli` and `config`.
