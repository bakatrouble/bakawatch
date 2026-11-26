//! The served router: every route the binary mounts, assembled in one place.
//!
//! The binary (`main.rs`) and the root integration tests build the router
//! through [`build_app`], so both see the same merge order and layers.

use std::sync::Arc;

use axum::Router;
use bakawatch_api::app::{build_api_router, surface};
use bakawatch_api::config::ApiConfig;
use bakawatch_api::routes::http_problem::with_problem_layer;
use bakawatch_api::session::session_layer;
use bakawatch_auth::session::accounts::SessionAccounts;
use bakawatch_media::ytdlp::YtDlp;
use bakawatch_ratelimit::metrics::RateLimitMetrics;
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_store::Store;
use bakawatch_ws::WsState;

use crate::config::ServeArgs;

/// Assemble the served router.
///
/// Order: the API and the WS route sit under the origin guard, then the OTLP
/// proxy and the SPA are merged, then the problem normalizer wraps all of
/// them, so every error answer carries the `bakawatch:problem` body. The
/// per-request span layer is outermost.
///
/// # Errors
///
/// A media proxy or media check that cannot be built from the config.
pub fn build_app(
    config: &ServeArgs,
    ws_config: &WsConfig,
    store: &Store,
    ytdlp: Option<YtDlp>,
    hub: &RoomHub,
    rate_metrics: &RateLimitMetrics,
) -> Result<Router, String> {
    let api_config = ApiConfig {
        api: config.api.clone(),
        auth: config.auth.clone(),
        media: config.media.clone(),
    };
    let api = build_api_router(
        &api_config,
        ws_config,
        store,
        ytdlp,
        hub,
        rate_metrics,
        crate::openapi::router(),
    )?;
    // The WS route: the session cookie lets a logged-in socket join as its
    // account. It shares the API's origin guard.
    let ws_state = WsState::new(hub.clone())
        .with_account_resolver(Arc::new(SessionAccounts::new(store.clone())));
    let ws = bakawatch_ws::router(ws_state)
        .layer(session_layer(store, config.api.public_domain.as_deref()));
    let mut app = surface(&config.api, api.merge(ws));
    // OTLP browser proxy: same-origin POST `/api/otlp/v1/*` to the
    // collector. Mounted only when the endpoint is set; otherwise 404.
    // Merged after the origin guard, so it stays unguarded like before.
    let client_ip = config.api.client_ip()?;
    match bakawatch_api::routes::otlp::router(config.telemetry.otlp_endpoint(), client_ip) {
        Some(otlp) => app = app.merge(otlp),
        None => {
            tracing::info!("otlp proxy disabled: TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT unset");
        }
    }
    // Web frontend (SPA): merged last so every API route above keeps
    // priority. Release serves the embedded `web/dist` bundle; debug
    // reverse-proxies the Vite dev server (`WEB_DEV_URL`, default
    // `http://127.0.0.1:5173`). Unknown `/api/*` paths stay 404.
    app = app.merge(crate::web::spa_router());
    // RFC 9457 normalizer over every route merged above, OTLP and SPA
    // included.
    let app = with_problem_layer(app);
    // One `http.server` span per request (method, route template, status).
    // Layered last so it covers every route above.
    Ok(app.layer(axum::middleware::from_fn(
        bakawatch_telemetry::http_span::http_span_middleware,
    )))
}
