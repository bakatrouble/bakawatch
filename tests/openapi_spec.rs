//! `GET /api/openapi.yaml`: the oas-forge HTTP OpenAPI document (S04, PLAN §3).
//!
//! The served document parses as YAML, carries the crate title and version,
//! lists every path in PLAN §2.2, registers the components for the request
//! and response types, documents errors as `application/problem+json` bodies
//! with the real [`bakasync_api::routes::rest::schema::problem`] shape, and names the
//! `sessionCookie` scheme the protected operations require.
//!
//! `committed_document_matches_annotations` regenerates the document from
//! the current annotations into a temp dir and compares it with
//! `crates/api/src/api/docs/openapi.yaml`: `cargo build` rewrites the committed file
//! (and `pnpm gen:api` in `web/`) whenever this fails. Shared plumbing
//! lives in [`helpers`]; scenarios are [`served`] (the served document)
//! and [`committed`] (the regeneration check).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

#[path = "openapi_spec/committed.rs"]
mod committed;
#[path = "openapi_spec/helpers.rs"]
mod helpers;
#[path = "openapi_spec/served.rs"]
mod served;
