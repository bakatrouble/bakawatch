// Unit tests for the binary target may unwrap/expect freely (see
// `Cargo.toml [lints]`); the served code still denies panicking helpers.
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

use std::net::SocketAddr;

use clap::Parser;

use bakasync_api::config::{AdminCommand, Cli, Commands, ServeConfig};

mod admin_create;
mod shutdown;

use admin_create::run_admin_create;
use shutdown::wait_for_shutdown_signal;

#[tokio::main]
async fn main() {
    // Load `.env` before parsing configuration (no-op when the file is absent).
    let _ = dotenvy::dotenv();

    // clap exits non-zero itself on parse errors (exit code 2).
    let cli = Cli::parse();
    // Telemetry owns the subscriber (base fmt output always; OTel layers only
    // when OTEL_EXPORTER_OTLP_ENDPOINT is set). Installed once, before any
    // log line. The guard flushes the batch exporters on shutdown.
    let _telemetry = bakasync_api::telemetry::init(&cli.serve);
    let Cli { command, serve } = cli;
    match command {
        Some(Commands::Admin { cmd }) => {
            let AdminCommand::Create { username } = cmd;
            run_admin_create(username, serve).await;
        }
        Some(Commands::Serve(cfg)) => run_serve(*cfg).await,
        // No subcommand means `serve`.
        None => run_serve(serve).await,
    }
}

async fn run_serve(mut config: ServeConfig) {
    config.normalize();
    if let Err(err) = config.validate() {
        tracing::error!("invalid configuration: {err}");
        std::process::exit(1);
    }
    tracing::info!("config: {}", config.summary());

    let ws_config = bakasync_api::ws_config::ws_config_from_serve(&config);
    let ws_state = bakasync_ws::ws::WsState::new().with_serve_config(ws_config.clone());
    // Best-effort Valkey handle for /api/health and /api/ready: a failed
    // connect logs and degrades (probes report Valkey down) instead of
    // refusing to start. The URL itself is required (validated above).
    let store = match &config.valkey_url {
        Some(url) => match bakasync_store::valkey::Store::connect_with_timeout(
            url,
            std::time::Duration::from_millis(config.valkey_op_timeout_ms),
        )
        .await
        {
            Ok(store) => Some(store),
            Err(err) => {
                tracing::warn!("valkey unavailable at startup ({err}); probes will report down");
                None
            }
        },
        None => None,
    };
    // WS room backend: live Valkey when available, fail-closed otherwise
    // (joins answer `room:error` internal until a store exists).
    let ws_state = ws_state.with_backend(match store.clone() {
        Some(store) => bakasync_ws::ws::RoomBackend::live(store),
        None => bakasync_ws::ws::RoomBackend::disabled(),
    });
    // Rate-limit rejection counters (N04): shared by the limited routes
    // (which count each 429) and /api/health (which snapshots them).
    let rate_metrics = bakasync_api::ratelimit::RateLimitMetrics::new();
    // yt-dlp handle, built once (N04): the media resolver and /api/health
    // share this handle, so the health statistics block is live. Without it
    // the media-check route stays unmounted and health reports null.
    let ytdlp = match bakasync_media::ytdlp::YtDlp::build(&ws_config.ytdlp).await {
        Ok(handle) => Some(handle),
        Err(err) => {
            tracing::warn!("media check disabled: yt-dlp unavailable ({err})");
            None
        }
    };
    // yt-dlp resolve-lease reclaim (N05, PLAN §4): re-queue abandoned
    // resolves on `media:ytdlp:pending-resolves` every
    // `derivedResolveReclaimIntervalMs`. Only with live Valkey: the fake and
    // disabled backends hold no leases.
    if let Some(live) = store.clone() {
        {
            let serve_cfg = ws_config.clone();
            let interval =
                bakasync_ws::realtime::playlist_reclaim::reclaim_task_interval(&serve_cfg);
            let leases = live.clone();
            bakasync_media::ytdlp::spawn_reclaim_task_with_shutdown(
                live.clone(),
                interval,
                ws_state.shutdown_watcher(),
                move |room_id: String, item_id: String| {
                    let store = leases.clone();
                    let serve = serve_cfg.clone();
                    async move {
                        bakasync_ws::realtime::playlist_reclaim::handle_abandoned_resolve_live(
                            &store, &serve, room_id, item_id,
                        )
                        .await
                    }
                },
            );
        }
    }
    let health_state = bakasync_api::routes::rest::HealthState::live(
        store.clone(),
        ws_state.clone(),
        ytdlp.clone(),
    )
    .with_rate_metrics(rate_metrics.clone());
    let mut app = bakasync_api::routes::rest::health::router(health_state)
        .merge(bakasync_api::routes::openapi::router())
        .merge(bakasync_ws::ws::router(ws_state.clone()));
    // Media proxy (T20): needs Valkey for its 7 d sliding token keys. Without
    // a store the route stays unmounted and token fetches 404 at the router.
    // (Cloned: the auth mount below needs the handle too.)
    if let Some(store) = store.clone() {
        let fanout = ws_state.fanout().clone();
        let metrics = rate_metrics.clone();
        match bakasync_api::routes::rest::proxy::router_with_metrics(
            store, &config, fanout, metrics,
        ) {
            Ok(proxy) => {
                app = app.merge(proxy);
            }
            Err(err) => {
                tracing::error!("media proxy disabled: {err}");
                std::process::exit(1);
            }
        }
    } else {
        tracing::warn!("media proxy disabled: valkey unavailable at startup");
    }
    // Playlist thumbnails (SYNC-147): disk-cached JPEG frames at
    // `GET /api/thumbnails/{key}`. Needs no store; always mounted.
    app = app.merge(bakasync_api::routes::rest::thumbnails::router());
    // Local upload (T22): always 410; the provider browser holds the File.
    app = app.merge(bakasync_api::routes::rest::local::router());
    // Media check (T22): SSRF-gated playability probe, 10/min per IP. The
    // check path never mints proxy tokens. Needs yt-dlp for non-native
    // URLs; without the shared handle the route stays unmounted (health
    // still reports the outage). (Built above and shared with /api/health.)
    // A missing handle was already warned about at build time.
    if let Some(handle) = ytdlp {
        match bakasync_api::routes::rest::media_check::production_router_with_metrics(
            &config,
            handle,
            rate_metrics.clone(),
        ) {
            Ok(check) => {
                app = app.merge(check);
            }
            Err(err) => {
                tracing::error!("media check disabled: {err}");
                std::process::exit(1);
            }
        }
    }
    // Valkey. Without a store the routes stay unmounted (health still
    // reports the outage).
    match store {
        Some(store) => {
            // Metadata backend (SYNC-163, one place): accounts, identities,
            // the room registry, and the audit log live in SQLite via
            // `SqlStore`; sessions, room state, presence, throttle counters,
            // and everything else stay in Valkey through the inner handle.
            // A dead metadata database refuses to start (fail-closed).
            let meta = bakasync_store::sql::SqlStore::connect(
                &config.database_url_resolved(),
                store.clone(),
            )
            .await
            .unwrap_or_else(|err| {
                tracing::error!("metadata database unavailable: {err}");
                std::process::exit(1)
            });
            // Share the SQL registry with every WS clone (creation registers
            // it, deletion removes from it) and sweep from it: candidates
            // from the registry, live Valkey recheck per room (SYNC-164).
            ws_state.set_meta(meta.clone());
            {
                let (registry, sweep) = (meta.clone(), store.clone());
                let live_registry = ws_state.registry().clone();
                bakasync_ws::realtime::sweep::spawn_sweep_task_with_shutdown(
                    registry,
                    sweep,
                    std::time::Duration::from_secs(config.temp_room_sweep_interval_secs),
                    ws_state.shutdown_watcher(),
                    move || {
                        let registry = live_registry.clone();
                        async move { registry.live_rooms().await }
                    },
                );
            }
            let session_layer = bakasync_api::auth::sessions::session_layer(
                &store,
                config.public_domain.as_deref(),
            );
            let auth_state =
                bakasync_api::routes::rest::auth::AuthState::new(meta.clone(), (&config).into());
            let me_state =
                bakasync_api::routes::rest::me::MeState::new(meta.clone(), (&config).into());
            let my_rooms_state =
                bakasync_api::routes::rest::my_rooms::MyRoomsState::new(meta.clone());
            let password_state = bakasync_api::routes::rest::account_routes::PasswordState::new(
                meta.clone(),
                bakasync_api::auth::sessions::ValkeySessionStore::new(store.clone()),
                (&config).into(),
            );
            let oidc_state = bakasync_api::routes::rest::oidc_routes::OidcState::new(
                meta.clone(),
                (&config).into(),
            );
            let rooms_state =
                bakasync_api::routes::rest::rooms::RoomsState::new(store.clone(), meta.clone())
                    .with_ws(ws_state.clone());
            let playlist_state = bakasync_api::routes::rest::playlist::PlaylistState::new(
                store.clone(),
                meta.clone(),
                config.clone(),
            )
            .with_ws(ws_state.clone());
            let admin_state = bakasync_api::routes::rest::admin::AdminState::new(
                meta.clone(),
                bakasync_api::auth::sessions::ValkeySessionStore::new(store.clone()),
            );
            // Local-file range route (L01): needs the store for caps, meta,
            // and blocks; fan-out + pending + providers come from WS state.
            if let Some(local_range) =
                bakasync_api::routes::rest::local_range::LocalRangeState::live(&ws_state)
            {
                app = app.merge(bakasync_api::routes::rest::local_range::router(
                    local_range.clone(),
                ));
                app = app.merge(bakasync_api::routes::rest::local_hls::router(local_range));
            }
            app = app
                .merge(bakasync_api::routes::rest::auth::router(auth_state))
                .merge(bakasync_api::routes::rest::me::router(me_state))
                .merge(bakasync_api::routes::rest::my_rooms::router(my_rooms_state))
                .merge(bakasync_api::routes::rest::account_routes::router(
                    password_state,
                ))
                .merge(bakasync_api::routes::rest::oidc_routes::router(oidc_state))
                .merge(bakasync_api::routes::rest::rooms::router(rooms_state))
                .merge(bakasync_api::routes::rest::playlist::router(playlist_state))
                .merge(bakasync_api::routes::rest::admin::router(
                    admin_state.clone(),
                ))
                .merge(bakasync_api::routes::rest::admin_rooms::router(admin_state))
                .layer(session_layer);
        }
        None => tracing::warn!("auth routes disabled: valkey unavailable at startup"),
    };
    // CSRF origin guard (SYNC-113): rejects cross-origin POST/PUT/PATCH/
    // DELETE by Origin (Referer fallback) before session Valkey I/O.
    // Layered here it wraps every route merged so far (health, WS, proxy,
    // auth, rooms, admin). The OTLP proxy (merged below) and the SPA stay
    // outside; WS (GET) and OTLP paths are exempt inside the guard anyway.
    let origin_guard = bakasync_api::routes::rest::origin_guard::OriginGuard::from_public_domain(
        config.public_domain.as_deref(),
    );
    app = app.layer(axum::middleware::from_fn_with_state(
        origin_guard,
        bakasync_api::routes::rest::origin_guard::guard_middleware,
    ));
    // OTLP browser proxy (SYNC-100): same-origin POST /api/otlp/v1/* to the
    // collector. Mounted only when the endpoint is set; otherwise 404.
    match bakasync_api::routes::rest::otlp::router(&config) {
        Some(otlp) => {
            app = app.merge(otlp);
        }
        None => tracing::info!("otlp proxy disabled: OTEL_EXPORTER_OTLP_ENDPOINT unset"),
    }
    // Web frontend (SPA): merged LAST so every API route above keeps
    // priority. Release serves the embedded `web/dist` bundle; debug
    // reverse-proxies the Vite dev server (`WEB_DEV_URL`, default
    // `http://127.0.0.1:5173`). Unknown `/api/*` paths stay 404.
    app = app.merge(bakasync::web::spa_router());
    // RFC 9457: an error answer without a problem body (axum rejections, the
    // 404/405 fallbacks, relayed upstream errors) is rewritten here. Outer to
    // every route, so it covers the SPA fallback and the OTLP proxy too.
    app = app.layer(axum::middleware::from_fn_with_state(
        bakasync_api::routes::rest::http_problem::PROBLEM_EXEMPT_PATHS,
        bakasync_api::routes::rest::http_problem::problem_normalizer,
    ));
    // One `http.server` span per request (method, route template, status).
    // Layered last so it covers every route above.
    app = app.layer(axum::middleware::from_fn(
        bakasync_api::telemetry::http_span_middleware,
    ));
    let addr = SocketAddr::from(([0, 0, 0, 0], config.port));
    tracing::info!(%addr, "listening");

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(%err, %addr, "failed to bind listener");
            std::process::exit(1);
        }
    };
    // `into_make_service_with_connect_info` feeds the peer address to the
    // rate-limit extractors and to the local-file IP bind (fail-closed when
    // absent, so production must provide it).
    let svc = app.into_make_service_with_connect_info::<SocketAddr>();
    if let Err(err) = axum::serve(listener, svc)
        .with_graceful_shutdown(async move {
            wait_for_shutdown_signal().await;
            // Drain-aware: every socket closes with a close frame (PLAN §2.2).
            ws_state.drain();
        })
        .await
    {
        tracing::error!(%err, "server error");
        std::process::exit(1);
    }
}
