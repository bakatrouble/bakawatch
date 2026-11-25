//! HTTP OpenAPI document: served at `GET /api/openapi.yaml`.
//!
//! The document is generated at build time by oas-forge from the doc
//! annotations next to the handlers (`build.rs` writes
//! `src/docs/openapi.yaml`). The YAML is embedded with `include_str!`,
//! so the binary carries the exact committed document.
//!
//! Scoping: every HTTP route block carries `/// @scope http` and the
//! generator runs with `.scope("http")`, so the AsyncAPI channel blocks in
//! `ws::schema` (and any future scoped document) stay out of this document.
//! Schema types carry bare `/// @openapi` (oas-forge has no per-item scope;
//! a `@scope` line on a type would leak into its description) and are
//! shared snippets: the scoped document keeps only the ones the HTTP
//! operations reference, so WS-only types never appear here.
//!
//! Auth: the API authenticates by session cookie (`bakawatch_session`, see
//! [`bakawatch_api::session::SESSION_COOKIE_NAME`]), documented as the
//! `sessionCookie` apiKey-in-cookie scheme; protected operations require it.
//! Errors are the real [`bakawatch_schema::http::ProblemBody`] bodies (oas-forge
//! `@problem` cannot express the `error`/`rooms` members), referenced as
//! `application/problem+json`.

use axum::{
    Router,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
    routing::get,
};

/// Root of the HTTP document for the oas-forge generator.
///
/// The generator reads the `@openapi` YAML below (with this block's
/// `@scope http`) as the document root: OpenAPI 3.1, title `bakawatch`, the
/// `sessionCookie` scheme for the session cookie. The crate version comes
/// from the `{{CARGO_PKG_VERSION}}` placeholder, filled in by `build.rs`.
/// @openapi
/// @scope http
/// openapi: 3.1.0
/// info: { title: bakawatch, version: "{{CARGO_PKG_VERSION}}" }
/// components:
///   securitySchemes:
///     sessionCookie:
///       type: apiKey
///       in: cookie
///       name: bakawatch_session
///       description: >-
///         Session cookie set by login and read by every protected operation.
///         Room and playlist mutations, and room deletion, also accept the
///         anonymous `userId` + `userSecret` pair in the body; those operations
///         list an empty alternative requirement, so their `security` reads as
///         "session cookie, or anonymous body".
// Anchor for the generator only (never called from Rust code).
#[allow(dead_code, reason = "anchors the OpenAPI doc comments; never called")]
fn http_api_root() {}

/// Committed YAML exports, embedded at compile time and served for the
/// `/docs/scalar` and `/docs/redoc` reference pages. Both carry the crate version
/// from the `{{CARGO_PKG_VERSION}}` placeholder at generation time.
const OPENAPI_YAML: &str = include_str!("docs/openapi.yaml");
const ASYNCAPI_YAML: &str = include_str!("docs/asyncapi.yaml");

async fn openapi_yaml() -> Response {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/yaml"),
        )],
        OPENAPI_YAML,
    )
        .into_response()
}

async fn asyncapi_yaml() -> Response {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/yaml"),
        )],
        ASYNCAPI_YAML,
    )
        .into_response()
}

/// Router serving `GET /api/openapi.yaml` and `GET /api/asyncapi.yaml`.
/// Merge with the other routers.
pub fn router() -> Router {
    Router::new()
        .route("/openapi.yaml", get(openapi_yaml))
        .route("/asyncapi.yaml", get(asyncapi_yaml))
}
