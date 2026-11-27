//! HTTP API layer: session, config, rate limits, telemetry, and the REST routes.
//!
//! Everything here depends on [`bakawatch_schema`], [`bakawatch_store`], [`bakawatch_media`],
//! [`bakawatch_realtime`] (the engine hub), and [`bakawatch_auth`] only. The WS route is not
//! part of this crate: the binary mounts it. Auth procedures (account rules, OIDC flows, caller
//! resolution) live in `bakawatch-auth`; this crate keeps the HTTP handlers,
//! the session cookie layer, and the session store.
//!
//! * [`config`]: the API-owned [`config::ApiArgs`] clap group plus the
//!   [`config::ApiConfig`] bundle the router builder reads.
//! * [`session`]: the session cookie layer and the Valkey session store.
//! * [`routes`]: the REST handlers plus the served OpenAPI document.
//! * [`bakawatch_auth::throttle`]: the store-backed login throttle (evaluate,
//!   check and record helpers over the store's throttle repo and key builder,
//!   applied by `bakawatch_auth::local::flow`).
//! * [`ratelimit_layers`]: the HTTP governor layers (denial-to-problem
//!   mapping plus the named per-route constructors) over
//!   `bakawatch-ratelimit`; the rejection counters live in
//!   `bakawatch_ratelimit::metrics` (snapshotted under `rateLimit`).
//!   Telemetry lives in `bakawatch-telemetry`; redaction is the single copy in
//!   [`bakawatch_telemetry::redact`].
//! * [`ws_config`]: the [`ws_config::ws_config`] seam filling the
//!   realtime-owned [`bakawatch_realtime::config::WsConfig`] from the owning
//!   args (the engine never reads the environment).

pub mod app;
pub mod config;
pub mod ratelimit_layers;
pub mod routes;
pub mod session;
pub mod ws_config;
