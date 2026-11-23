//! API router assembly: the `/api` nest plus the top-level WS route.
//!
//! The binary owns the store connection, the yt-dlp handle, the background
//! tasks, the OTLP proxy, the SPA, and the outer layers. This module owns
//! everything under `/api`: it builds the nested API router with its own 404
//! fallback, merges the WS router at top level, then applies the origin
//! guard. The session layer wraps only the auth group. The caller merges OTLP
//! and the SPA afterwards and adds the span layer outermost. The problem
//! normalizer is applied here, on the API surface only.

use axum::Router;
use axum::http::StatusCode;

use crate::routes::http_problem::{problem_for_status, with_problem_layer};
use crate::routes::{
    account_routes, admin, admin_rooms, auth, health, local, local_hls, local_range, me,
    media_check, my_rooms, oidc_routes, origin_guard, playlist, proxy, rooms, thumbnails,
};
use crate::session::layer::session_layer;
use bakawatch_auth::session_store::ValkeySessionStore;
use bakawatch_config::ServeConfig;
use bakawatch_ratelimit::metrics::RateLimitMetrics;
use bakawatch_store::Store;
use bakawatch_ws::WsState;

async fn api_not_found() -> axum::response::Response {
    problem_for_status(StatusCode::NOT_FOUND)
}

/// The nine session-gated mounts, merged into one router. The session layer
/// wraps only this group.
fn auth_group(config: &ServeConfig, store: &Store, ws_state: &WsState) -> Router {
    let auth_state = auth::AuthState::new(store.clone(), config.into());
    let me_state = me::MeState::new(store.clone(), config.into());
    let my_rooms_state = my_rooms::MyRoomsState::new(store.clone());
    let password_state = account_routes::PasswordState::new(
        store.clone(),
        ValkeySessionStore::new(store.sessions.clone()),
        config.into(),
    );
    let oidc_state =
        oidc_routes::OidcState::new(store.clone(), oidc_routes::oidc_config_from_serve(config));
    let rooms_state = rooms::RoomsState::new(store.clone()).with_ws(ws_state.clone());
    let playlist_state =
        playlist::PlaylistState::new(store.clone(), config.clone()).with_ws(ws_state.clone());
    let admin_state = admin::AdminState::new(
        store.clone(),
        ValkeySessionStore::new(store.sessions.clone()),
    );
    Router::new()
        .merge(auth::router(auth_state))
        .merge(me::router(me_state))
        .merge(my_rooms::router(my_rooms_state))
        .merge(account_routes::router(password_state))
        .merge(oidc_routes::router(oidc_state))
        .merge(rooms::router(rooms_state))
        .merge(playlist::router(playlist_state))
        .merge(admin::router(admin_state.clone()))
        .merge(admin_rooms::router(admin_state))
        .layer(session_layer(
            &store.sessions,
            config.public_domain.as_deref(),
        ))
}

/// Build the combined API router: the `/api` nest (with its own 404
/// fallback) plus the top-level WS route, wrapped in the origin guard. `docs`
/// is the document router the binary owns (`bakawatch::openapi::router`),
/// merged into the nest. The problem normalizer wraps the result; the SPA
/// and OTLP are not part of it (the binary merges them afterwards).
///
/// # Errors
///
/// A media proxy or media check that cannot be built from the config.
pub fn build_api_router(
    config: &ServeConfig,
    store: &Store,
    ytdlp: Option<bakawatch_media::ytdlp::YtDlp>,
    ws_state: WsState,
    rate_metrics: &RateLimitMetrics,
    docs: Router,
) -> Result<Router, String> {
    // Joins resolve the session's account against the SQL rows on each
    // `room:join`.
    let ws_state = ws_state.with_account_resolver(std::sync::Arc::new(
        crate::session::accounts::SessionAccounts::new(store.clone()),
    ));
    let health_state = health::HealthState::live(store, &ws_state, ytdlp.as_ref())
        .with_rate_metrics(rate_metrics.clone());
    let fanout = ws_state.fanout().clone();
    let proxy = proxy::router_with_metrics(store, config, &fanout, rate_metrics.clone())
        .map_err(|err| format!("media proxy disabled: {err}"))?;
    let mut api = health::router(health_state)
        .merge(docs)
        .merge(proxy)
        .merge(thumbnails::router())
        .merge(local::router());
    if let Some(handle) = ytdlp {
        let check =
            media_check::production_router_with_metrics(config, handle, rate_metrics.clone())
                .map_err(|err| format!("media check disabled: {err}"))?;
        api = api.merge(check);
    }
    if let Some(local_range) = local_range::live_range_service(&ws_state) {
        api = api.merge(local_range::router(local_range.clone()));
        api = api.merge(local_hls::router(local_range));
    }
    api = api.merge(auth_group(config, store, &ws_state));
    api = api.fallback(api_not_found);
    let api_nested = Router::new().nest("/api", api);
    // The WS upgrade needs the session too, so a logged-in socket joins as
    // its account.
    let ws = bakawatch_ws::router(ws_state).layer(session_layer(
        &store.sessions,
        config.public_domain.as_deref(),
    ));
    let mut combined = api_nested.merge(ws);
    let origin_guard =
        origin_guard::OriginGuard::from_public_domain(config.public_domain.as_deref());
    combined = combined.layer(axum::middleware::from_fn_with_state(
        origin_guard,
        origin_guard::guard_middleware,
    ));
    // RFC 9457 for the API surface: outermost here, so the origin guard's
    // answers are covered too. The SPA and OTLP are merged by the binary
    // afterwards and stay outside this layer.
    Ok(with_problem_layer(combined))
}
