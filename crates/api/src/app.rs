//! API router assembly: the `/api` nest plus the top-level WS route.
//!
//! The binary owns Valkey/SQL/yt-dlp connections, the background tasks, the
//! OTLP proxy, the SPA, and the outer layers. This module owns everything
//! under `/api` (plus WS, which shares the session layer): it builds the
//! nested API router with its own 404 fallback, merges the WS router at top
//! level, then applies the session layer (when a store exists) and the
//! origin guard. The caller merges OTLP and the SPA afterwards and adds the
//! problem normalizer and span layers outermost.

use axum::Router;
use axum::http::StatusCode;

use crate::auth::sessions::{ValkeySessionStore, session_layer};
use crate::config::ServeConfig;
use crate::ratelimit::RateLimitMetrics;
use crate::routes::openapi;
use crate::routes::rest::http_problem::problem_for_status;
use crate::routes::rest::{
    account_routes, admin, admin_rooms, auth, health, local, local_hls, local_range, me,
    media_check, my_rooms, oidc_routes, origin_guard, playlist, proxy, rooms, thumbnails,
};
use bakasync_media::ytdlp::YtDlp;
use bakasync_store::sql::SqlStore;
use bakasync_store::valkey::Store;
use bakasync_ws::ws::WsState;

/// Optional backends, built once by the binary so the store is not cloned
/// and checked in several places. `store` is the Valkey handle (probes
/// degrade without it); `meta` is the SQL metadata backend (fail-closed when
/// `store` exists but `meta` is missing); `ytdlp` is the shared media-check
/// handle (the check route stays unmounted without it).
#[derive(Clone)]
pub struct Backends {
    /// Live Valkey handle, if connected.
    pub store: Option<Store>,
    /// SQL metadata backend, if connected.
    pub meta: Option<SqlStore>,
    /// Shared yt-dlp handle, if built.
    pub ytdlp: Option<YtDlp>,
}

async fn api_not_found() -> axum::response::Response {
    problem_for_status(StatusCode::NOT_FOUND)
}

/// The nine session-gated mounts, merged into one router. The session layer
/// itself is applied by [`build_api_router`] at the combined level (covering
/// the API nest and WS) so logged-in WS upgrades keep their identity.
fn auth_group(config: &ServeConfig, store: &Store, meta: &SqlStore, ws_state: &WsState) -> Router {
    let auth_state = auth::AuthState::new(meta.clone(), config.into());
    let me_state = me::MeState::new(meta.clone(), config.into());
    let my_rooms_state = my_rooms::MyRoomsState::new(meta.clone());
    let password_state = account_routes::PasswordState::new(
        meta.clone(),
        ValkeySessionStore::new(store.clone()),
        config.into(),
    );
    let oidc_state = oidc_routes::OidcState::new(meta.clone(), config.into());
    let rooms_state = rooms::RoomsState::new(store.clone(), meta.clone()).with_ws(ws_state.clone());
    let playlist_state = playlist::PlaylistState::new(store.clone(), meta.clone(), config.clone())
        .with_ws(ws_state.clone());
    let admin_state = admin::AdminState::new(meta.clone(), ValkeySessionStore::new(store.clone()));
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
}

/// Build the combined API router: the `/api` nest (with its own 404
/// fallback) plus the top-level WS route, wrapped in the session layer (only
/// with a store) and the origin guard. No SPA, no outer layers: the binary
/// merges OTLP and the SPA afterwards and adds the normalizer and span.
pub fn build_api_router(
    config: &ServeConfig,
    backends: &Backends,
    ws_state: WsState,
    rate_metrics: &RateLimitMetrics,
) -> Result<Router, String> {
    let health_state =
        health::HealthState::live(backends.store.as_ref(), &ws_state, backends.ytdlp.as_ref())
            .with_rate_metrics(rate_metrics.clone());
    let mut api = health::router(health_state).merge(openapi::router());
    if let Some(store) = backends.store.clone() {
        let fanout = ws_state.fanout().clone();
        let metrics = rate_metrics.clone();
        match proxy::router_with_metrics(store, config, &fanout, metrics) {
            Ok(proxy) => {
                api = api.merge(proxy);
            }
            Err(err) => return Err(format!("media proxy disabled: {err}")),
        }
    } else {
        tracing::warn!("media proxy disabled: valkey unavailable at startup");
    }
    api = api.merge(thumbnails::router()).merge(local::router());
    if let Some(handle) = backends.ytdlp.clone() {
        match media_check::production_router_with_metrics(config, handle, rate_metrics.clone()) {
            Ok(check) => {
                api = api.merge(check);
            }
            Err(err) => return Err(format!("media check disabled: {err}")),
        }
    }
    let session_layer_opt = if let Some(store) = backends.store.clone() {
        let Some(meta) = backends.meta.clone() else {
            return Err("metadata database unavailable: missing handle".to_owned());
        };
        if let Some(local_range) = local_range::LocalRangeState::live(&ws_state) {
            api = api.merge(local_range::router(local_range.clone()));
            api = api.merge(local_hls::router(local_range));
        }
        api = api.merge(auth_group(config, &store, &meta, &ws_state));
        Some(session_layer(&store, config.public_domain.as_deref()))
    } else {
        tracing::warn!("auth routes disabled: valkey unavailable at startup");
        None
    };
    api = api.fallback(api_not_found);
    let api_nested = Router::new().nest("/api", api);
    let mut combined = api_nested.merge(bakasync_ws::ws::router(ws_state));
    if let Some(layer) = session_layer_opt {
        combined = combined.layer(layer);
    }
    let origin_guard =
        origin_guard::OriginGuard::from_public_domain(config.public_domain.as_deref());
    combined = combined.layer(axum::middleware::from_fn_with_state(
        origin_guard,
        origin_guard::guard_middleware,
    ));
    Ok(combined)
}
