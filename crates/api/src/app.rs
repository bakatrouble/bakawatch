//! API router assembly: the `/api` nest, and the surface wrapper.
//!
//! The binary owns the store connection, the yt-dlp handle, the engine hub,
//! the WS route, the background tasks, the SPA, and the
//! outer layers. This module owns everything under `/api`: it builds the
//! nested API router with its own 404 fallback. [`surface`] then wraps the
//! API and the WS route together in the origin guard. The session layer wraps
//! only the auth group.

use axum::Router;
use axum::http::StatusCode;

use crate::config::{ApiArgs, ApiConfig};
use crate::routes::account::{self as account, me};
use crate::routes::admin::{self, rooms as admin_rooms};
use crate::routes::auth::{self as auth, oidc};
use crate::routes::local::{self as local, range as local_range};
use crate::routes::media::{check as media_check, fonts, proxy, thumbnails};
use crate::routes::rooms::{self as rooms, create as room_create, my_rooms, playlist};
use crate::routes::transport::problem::problem_for_status;
use crate::routes::transport::{health, origin_guard, telemetry, tunnel};
use crate::session::session_layer;
use bakawatch_auth::config::AuthArgs;
use bakawatch_auth::session::store::ValkeySessionStore;
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_ratelimit::metrics::RateLimitMetrics;
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_store::Store;

async fn api_not_found() -> axum::response::Response {
    problem_for_status(StatusCode::NOT_FOUND)
}

impl ApiArgs {
    /// The session-gated mounts, merged into one router. The session layer
    /// wraps only this group.
    fn auth_group(
        &self,
        auth_args: &AuthArgs,
        client_ip: &ClientIpExtractor,
        ws_config: &WsConfig,
        store: &Store,
        hub: &RoomHub,
    ) -> Router {
        let auth_state =
            auth::AuthState::new(store.clone(), auth_args.into()).with_client_ip(client_ip.clone());
        let me_state = me::MeState::new(store.clone(), auth_args.into());
        let my_rooms_state = my_rooms::MyRoomsState::new(store.clone());
        let password_state = account::PasswordState::new(
            store.clone(),
            ValkeySessionStore::new(store.clone()),
            auth_args.into(),
        );
        let oidc_state = oidc::OidcState::new(
            store.clone(),
            bakawatch_auth::oidc::flow::OidcConfig::from(auth_args),
        );
        let room_create_state = room_create::RoomCreateState::new(store.clone(), ws_config.clone());
        let rooms_state = rooms::RoomsState::new(store.clone()).with_hub(hub.clone());
        let playlist_state =
            playlist::PlaylistState::new(store.clone(), ws_config.clone()).with_hub(hub.clone());
        let admin_state = admin::AdminState::new(store.clone());
        Router::new()
            .merge(auth::router(auth_state))
            .merge(me::router(me_state))
            .merge(my_rooms::router(my_rooms_state))
            .merge(account::router(password_state))
            .merge(oidc::router(oidc_state))
            .merge(room_create::router(room_create_state, client_ip.clone()))
            .merge(rooms::router(rooms_state))
            .merge(playlist::router(playlist_state))
            .merge(admin::router(admin_state.clone()))
            .merge(admin_rooms::router(admin_state))
            .layer(session_layer(store, self.public_domain.as_deref()))
    }

    /// The API surface: `router` (the `/api` nest and the WS route) wrapped in
    /// the origin guard. The RFC 9457 normalizer is not applied here: the binary
    /// applies it once to the whole served router (`bakawatch::app::build_app`),
    /// so the merged SPA route gets the problem body too.
    pub fn surface(&self, router: Router) -> Router {
        let origin_guard =
            origin_guard::OriginGuard::from_public_domain(self.public_domain.as_deref());
        router.layer(axum::middleware::from_fn_with_state(
            origin_guard,
            origin_guard::guard_middleware,
        ))
    }
}

impl ApiConfig {
    /// Build the `/api` router: every REST route under the nest, with its own
    /// 404 fallback. `docs` is the document router the binary owns
    /// (`bakawatch::openapi::router`), merged into the nest. The caller wraps the
    /// result with [`surface`] together with the WS route.
    ///
    /// # Errors
    ///
    /// A media proxy or media check that cannot be built from the config.
    pub fn build_api_router(
        &self,
        ws_config: &WsConfig,
        store: &Store,
        ytdlp: Option<bakawatch_media::ytdlp::YtDlp>,
        hub: &RoomHub,
        rate_metrics: &RateLimitMetrics,
        docs: Router,
    ) -> Result<Router, String> {
        let client_ip = self.api.client_ip()?;
        let health_state = health::HealthState::live(store, hub, ytdlp.as_ref())
            .with_rate_metrics(rate_metrics.clone());
        let fanout = hub.fanout().clone();
        let proxy = proxy::router_with_metrics(
            store,
            &self.media,
            ws_config,
            &fanout,
            rate_metrics.clone(),
            client_ip.clone(),
        )
        .map_err(|err| format!("media proxy disabled: {err}"))?;
        let mut api = health::router(health_state)
            .merge(docs)
            .merge(telemetry::router(self.telemetry.clone()))
            .merge(proxy)
            .merge(thumbnails::router())
            .merge(fonts::router())
            .merge(local::router());
        if let Some(handle) = ytdlp {
            let check = media_check::production_router_with_metrics(
                &self.media,
                handle,
                rate_metrics.clone(),
                client_ip.clone(),
            )
            .map_err(|err| format!("media check disabled: {err}"))?;
            api = api.merge(check);
        }
        if let Some(local_range) = local_range::live_range_service(hub, client_ip.clone()) {
            api = api.merge(local_range::router(local_range));
        }
        api = api.merge(
            self.api
                .auth_group(&self.auth, &client_ip, ws_config, store, hub),
        );
        if let Some(target) = self.telemetry.browser_tunnel() {
            api = api.merge(tunnel::router(target, client_ip.clone()));
        }
        api = api.fallback(api_not_found);
        Ok(Router::new().nest("/api", api))
    }
}
