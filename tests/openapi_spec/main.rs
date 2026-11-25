//! `GET /api/openapi.yaml`: the oas-forge HTTP OpenAPI document (S04).
//!
//! The served document parses as YAML, carries the crate title and version,
//! lists every path, registers the components for the request
//! and response types, documents errors as `application/problem+json` bodies
//! with the real [`bakawatch_schema::http::ProblemBody`] shape, and names the
//! `sessionCookie` scheme the protected operations require.
//!
//! `committed_document_matches_annotations` regenerates the document from
//! the current annotations into a temp dir and compares it with
//! `src/docs/openapi.yaml`: `cargo build` rewrites the committed file
//! (and `pnpm gen:api` in `web/`) whenever this fails. Shared plumbing
//! lives in [`helpers`]; scenarios are [`served`] (the served document)
//! and [`committed`] (the regeneration check).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

#[path = "committed.rs"]
mod committed;
#[path = "helpers.rs"]
mod helpers;
#[path = "served.rs"]
mod served;
