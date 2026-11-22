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
use std::process::ExitCode;

use clap::Parser;

use bakasync_api::app::{Backends, build_api_router};
use bakasync_config::{AdminCommand, Cli, Commands, ServeConfig};

mod admin_create;
mod shutdown;

use admin_create::run_admin_create;
use shutdown::wait_for_shutdown_signal;

#[tokio::main]
async fn main() -> ExitCode {
    // Load `.env` before parsing configuration (no-op when the file is absent).
    let _ = dotenvy::dotenv();

    // clap exits non-zero itself on parse errors (exit code 2).
    let cli = Cli::parse();
    // Telemetry owns the subscriber (base fmt output always; OTel layers only
    // when OTEL_EXPORTER_OTLP_ENDPOINT is set). Installed once, before any
    // log line. The guard flushes the batch exporters on shutdown.
    let _telemetry = bakasync_telemetry::init::init(
        &bakasync_api::telemetry_config::telemetry_config_from_serve(&cli.serve),
    );
    let Cli { command, serve } = cli;
    match command {
        Some(Commands::Admin { cmd }) => {
            let AdminCommand::Create { username } = cmd;
            run_admin_create(username, serve).await;
            ExitCode::SUCCESS
        }
        Some(Commands::Serve(cfg)) => run_serve(*cfg).await,
        // No subcommand means `serve`.
        None => run_serve(serve).await,
    }
}

#[allow(clippy::too_many_lines)] // startup wiring runs in dependency order; splitting would scatter init sequencing.
async fn run_serve(mut config: ServeConfig) -> ExitCode {
    config.normalize();
    if let Err(err) = config.validate() {
        tracing::error!("invalid configuration: {err}");
        return ExitCode::FAILURE;
    }
    tracing::info!("config: {}", config.summary());

    let ws_config = bakasync_api::ws_config::ws_config_from_serve(&config);
    let ws_state = bakasync_ws::ws::WsState::new().with_serve_config(ws_config.clone());
    // Best-effort Valkey handle for `/api/health` and `/api/ready`: a failed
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
    // (which count each 429) and `/api/health` (which snapshots them).
    let rate_metrics = bakasync_ratelimit::metrics::RateLimitMetrics::new();
    // yt-dlp handle, built once (N04): the media resolver and `/api/health`
    // share this handle, so the health statistics block is live. Without it
    // the media-check route stays unmounted and health reports null.
    let ytdlp = match bakasync_media::ytdlp::YtDlp::build(&ws_config.ytdlp).await {
        Ok(handle) => Some(handle),
        Err(err) => {
            tracing::warn!("media check disabled: yt-dlp unavailable ({err})");
            None
        }
    };
    // yt-dlp resolve-lease reclaim (N05): re-queue abandoned
    // resolves on `media:ytdlp:pending-resolves` every
    // `derivedResolveReclaimIntervalMs`. Only with live Valkey: the fake and
    // disabled backends hold no leases.
    if let Some(live) = store.clone() {
        let serve_cfg = ws_config.clone();
        let interval = bakasync_ws::realtime::playlist_reclaim::reclaim_task_interval(&serve_cfg);
        let leases = live.clone();
        bakasync_media::ytdlp::spawn_reclaim_task_with_shutdown(
            live.clone(),
            interval,
            ws_state.shutdown_watcher(),
            move |room_id: String, item_id: String| {
                let store = leases.clone();
                let serve = serve_cfg.clone();
                async move {
                    Box::pin(
                        bakasync_ws::realtime::playlist_reclaim::handle_abandoned_resolve_live(
                            &store, &serve, room_id, item_id,
                        ),
                    )
                    .await
                }
            },
        );
    }
    // Metadata backend (one place): accounts, identities,
    // the room registry, and the audit log live in SQLite via
    // `SqlStore`; sessions, room state, presence, throttle counters,
    // and everything else stay in Valkey through the inner handle.
    // A dead metadata database refuses to start (fail-closed).
    let meta = if let Some(ref store_handle) = store {
        match bakasync_store::sql::SqlStore::connect(
            &config.database_url_resolved(),
            store_handle.clone(),
        )
        .await
        {
            Ok(meta) => Some(meta),
            Err(err) => {
                tracing::error!("metadata database unavailable: {err}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };
    if let (Some(registry), Some(sweep_store)) = (meta.clone(), store.clone()) {
        // Share the SQL registry with every WS clone (creation registers
        // it, deletion removes from it) and sweep from it: candidates
        // from the registry, live Valkey recheck per room.
        ws_state.set_meta(registry.clone());
        let live_registry = ws_state.registry().clone();
        bakasync_ws::realtime::sweep::spawn_sweep_task_with_shutdown(
            registry,
            sweep_store,
            std::time::Duration::from_secs(config.temp_room_sweep_interval_secs),
            ws_state.shutdown_watcher(),
            move || {
                let registry = live_registry.clone();
                async move { registry.live_rooms().await }
            },
        );
    } else {
        tracing::warn!("auth routes disabled: valkey unavailable at startup");
    }
    let backends = Backends {
        store: store.clone(),
        meta: meta.clone(),
        ytdlp: ytdlp.clone(),
    };
    let mut app = match build_api_router(&config, &backends, ws_state.clone(), &rate_metrics) {
        Ok(app) => app,
        Err(err) => {
            tracing::error!("{err}");
            return ExitCode::FAILURE;
        }
    };
    // OTLP browser proxy: same-origin POST `/api/otlp/v1/*` to the
    // collector. Mounted only when the endpoint is set; otherwise 404.
    // Merged after the origin guard, so it stays unguarded like before.
    if let Some(otlp) = bakasync_api::routes::rest::otlp::router(&config) {
        app = app.merge(otlp);
    } else {
        tracing::info!("otlp proxy disabled: OTEL_EXPORTER_OTLP_ENDPOINT unset");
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
        bakasync_telemetry::http_span::http_span_middleware,
    ));
    let addr = SocketAddr::from(([0, 0, 0, 0], config.port));
    tracing::info!(%addr, "listening");

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(%err, %addr, "failed to bind listener");
            return ExitCode::FAILURE;
        }
    };
    // `into_make_service_with_connect_info` feeds the peer address to the
    // rate-limit extractors and to the local-file IP bind (fail-closed when
    // absent, so production must provide it).
    let svc = app.into_make_service_with_connect_info::<SocketAddr>();
    if let Err(err) = axum::serve(listener, svc)
        .with_graceful_shutdown(async move {
            wait_for_shutdown_signal().await;
            // Drain-aware: every socket closes with a close frame.
            ws_state.drain();
        })
        .await
    {
        tracing::error!(%err, "server error");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
