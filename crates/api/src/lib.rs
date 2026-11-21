//! HTTP API layer: auth, config, rate limits, telemetry, and the REST routes (SYNC-208).
//!
//! Split out of the `bakasync` monolith (step 7): everything here depends on
//! [`bakasync_domain`], [`bakasync_store`], [`bakasync_media`], and
//! [`bakasync_ws`] only, never on the monolith. The monolith (`bakasync`)
//! re-exports these items from their original `bakasync::auth::*`,
//! `bakasync::config::*`, `bakasync::ratelimit::*`,
//! `bakasync::telemetry::*`, and `bakasync::api::{rest, openapi}` paths, so
//! `main.rs` and the integration tests keep working unchanged.
//!
//! * [`auth`]: local accounts, OIDC, sessions — the HTTP/session auth the
//!   API layer and `main` use.
//! * [`routes`]: the REST handlers (`api::rest`; the module name is still
//!   undecided and keeps its current `api/rest` shape for this step) plus
//!   the served OpenAPI document (`api::openapi`).
//! * [`config`]: [`config::ServeConfig`] and the clap CLI loader.
//! * [`ratelimit`]: the HTTP governor machinery, the store-backed login
//!   throttle, and the rejection counters. The WS-only bucket types live in
//!   [`bakasync_ws::ratelimit`] and are re-exported here.
//! * [`telemetry`]: the OTLP/exporter setup, the `http.server` span
//!   middleware, and [`telemetry::redact`] (single copy in
//!   [`bakasync_domain`], re-exported).
//! * [`ws_config`]: the [`ws_config::ws_config_from_serve`] seam filling the
//!   ws-owned [`bakasync_ws::WsConfig`] from [`config::ServeConfig`] (the ws
//!   crate never imports the config layer).

// See the crate `Cargo.toml [lints]`: test code may unwrap/expect freely,
// while production builds warn on panicking helpers.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::dbg_macro,
        clippy::todo,
        clippy::unimplemented
    )
)]

pub mod auth;
pub mod config;
pub mod ratelimit;
pub mod routes;
pub mod telemetry;
pub mod ws_config;
