//! HTTP API layer: session, config, rate limits, telemetry, and the REST routes.
//!
//! Everything here depends on [`bakawatch_schema`], [`bakawatch_store`], [`bakawatch_media`], and
//! [`bakawatch_ws`] only. Auth procedures (account rules, OIDC flows, caller
//! resolution) live in `bakawatch-auth`; this crate keeps the HTTP handlers,
//! the session cookie layer, and the session store.
//!
//! * [`session`]: the session cookie layer and the Valkey session store.
//! * [`routes`]: the REST handlers plus the served OpenAPI document.
//! * [`telemetry_config`]: the [`telemetry_config::telemetry_config_from_serve`] seam filling the
//!   telemetry-owned [`bakawatch_telemetry::init::TelemetryConfig`] from [`bakawatch_config::ServeConfig`].
//! * [`login_throttle`]: the store-backed login throttle: evaluate, check
//!   and record helpers over the [`bakawatch_store::throttle`] seam.
//! * [`ratelimit_layers`]: the HTTP governor layers (denial-to-problem
//!   mapping plus the named per-route constructors) over
//!   `bakawatch-ratelimit`; the rejection counters live in
//!   `bakawatch_ratelimit::metrics` (snapshotted under `rateLimit`).
//!   Telemetry lives in `bakawatch-telemetry`; redaction is the single copy in
//!   [`bakawatch_telemetry::redact`].
//! * [`ws_config`]: the [`ws_config::ws_config_from_serve`] seam filling the
//!   ws-owned [`bakawatch_realtime::config::WsConfig`] from [`bakawatch_config::ServeConfig`] (the ws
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
pub mod ratelimit_layers;
pub mod routes;
pub mod session;
pub mod telemetry_config;
pub mod ws_config;
