//! HTTP API layer: auth, config, rate limits, telemetry, and the REST routes.
//!
//! Everything here depends on [`bakasync_domain`], [`bakasync_store`], [`bakasync_media`], and
//! [`bakasync_ws`] only.
//!
//! * [`auth`]: local accounts, OIDC, sessions — the HTTP/session auth the
//!   API layer and `main` use.
//! * [`routes`]: the REST handlers plus the served OpenAPI document.
//! * [`config`]: [`config::ServeConfig`] and the clap CLI loader.
//! * [`ratelimit`]: the HTTP governor machinery, the store-backed login
//!   throttle, and the rejection counters.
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

pub mod app;
pub mod auth;
pub mod config;
pub mod ratelimit;
pub mod routes;
pub mod telemetry;
pub mod ws_config;
