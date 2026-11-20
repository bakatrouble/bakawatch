//! HTTP OpenAPI document (PLAN §3): served at `GET /api.json`.
//!
//! The document is generated at build time by oas-forge from the doc
//! annotations next to the handlers (`cargo run --example export_openapi`
//! writes `docs/openapi/openapi.json`); this module only serves that
//! committed file with the version set to the crate version.
//!
//! Scoping: every HTTP route block carries `/// @scope http` and the
//! generator runs with `.scope("http")`, so the AsyncAPI channel blocks in
//! `ws_schema` (and any future scoped document) stay out of this document.
//! Schema types carry bare `/// @openapi` (oas-forge has no per-item scope;
//! a `@scope` line on a type would leak into its description) and are
//! shared snippets: the scoped document keeps only the ones the HTTP
//! operations reference, so WS-only types never appear here.
//!
//! Auth: the API authenticates by session cookie (`bakasync_session`, see
//! [`crate::auth::sessions::SESSION_COOKIE_NAME`]), documented as the
//! `sessionCookie` apiKey-in-cookie scheme; protected operations require it.
//! Errors are the real [`crate::problem_schema`] bodies (oas-forge
//! `@problem` cannot express the `error`/`rooms` members), referenced as
//! `application/problem+json`.

use std::sync::OnceLock;

use axum::{Json, Router, routing::get};
use serde_json::Value;

/// Root of the HTTP document for the oas-forge generator.
///
/// The generator reads the `@openapi` YAML below (with this block's
/// `@scope http`) as the document root: OpenAPI 3.1, title `bakasync`, the
/// `sessionCookie` scheme for the session cookie. The crate version is
/// baked in by `examples/export_openapi.rs` (the generator placeholder
/// would fall back to `0.0.0` when the env var is absent at generation
/// time) and re-asserted at serve time in [`api_json`].
/// @openapi
/// @scope http
/// openapi: 3.1.0
/// info: { title: bakasync, version: "0.0.0" }
/// components:
///   securitySchemes:
///     sessionCookie:
///       type: apiKey
///       in: cookie
///       name: bakasync_session
///       description: Session cookie set by login and read by every protected operation.
// Anchor for the generator only (never called from Rust code).
#[allow(dead_code)]
fn http_api_root() {}

/// The committed document, parsed once, with the version set to the crate
/// version (the file on disk carries the version from the last export).
fn spec() -> Value {
    static SPEC: OnceLock<Value> = OnceLock::new();
    SPEC.get_or_init(|| {
        let mut doc: Value = serde_json::from_str(include_str!("../docs/openapi/openapi.json"))
            .expect("docs/openapi/openapi.json parses");
        doc["info"]["version"] = Value::String(env!("CARGO_PKG_VERSION").to_owned());
        doc
    })
    .clone()
}

/// Serve the spec with the version set to the crate version.
async fn api_json() -> Json<Value> {
    Json(spec())
}

/// Router serving `GET /api.json`. Merge with the other routers.
pub fn router() -> Router {
    Router::new().route("/api.json", get(api_json))
}
