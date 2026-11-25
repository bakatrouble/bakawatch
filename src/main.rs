use std::net::SocketAddr;
use std::process::ExitCode;

use clap::Parser;

use bakawatch_api::app::{build_api_router, surface};
use bakawatch_api::session::session_layer;
use bakawatch_auth::session::accounts::SessionAccounts;

mod shutdown;

use bakawatch::cli::admin::create::run_create;
use bakawatch::cli::{AdminCommand, Cli};
use bakawatch::config::ServeArgs;
use shutdown::wait_for_shutdown_signal;

#[tokio::main]
async fn main() -> ExitCode {
    // clap exits non-zero itself on parse errors (exit code 2).
    let Cli { command, serve } = Cli::parse();
    // `serve <flags>` wins over the top-level flags when both are given.
    let (flags, admin) = match command {
        Some(bakawatch::cli::Commands::Serve(flags)) => {
            let mut flags = *flags;
            // clap accepts the file selectors on either side of `serve`; a
            // `--config` the operator typed at the top level must not be
            // dropped, because it decides what is read. Value flags keep the
            // subcommand level authoritative, as they always were.
            flags.config = flags.config.or(serve.config);
            flags.env_file = flags.env_file.or(serve.env_file);
            (flags, None)
        }
        Some(bakawatch::cli::Commands::Admin { cmd }) => (serve, Some(cmd)),
        // No subcommand means `serve`.
        None => (serve, None),
    };
    // The layered loader: TOML file < `.env` file < environment < flags. No
    // file is read unless `--config`/`--env-file` (or their env names) select
    // one, so production never reads a stray `./.env`.
    let loaded = match bakawatch::config::load(&flags) {
        Ok(loaded) => loaded,
        Err(err) => {
            // Before the subscriber exists, so write straight to stderr.
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let config = loaded.config;
    // Telemetry owns the subscriber (base fmt output always; OTel layers only
    // when TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT is set). Installed once,
    // before any log line. The guard flushes the batch exporters on shutdown.
    let _telemetry = bakawatch_telemetry::init::init(&config.telemetry.telemetry_config());
    // Per-key provenance, secrets redacted; debug level keeps normal runs
    // quiet.
    tracing::debug!("config sources:\n{}", loaded.report);
    match admin {
        Some(AdminCommand::Create { username }) => {
            run_create(username, config).await;
            ExitCode::SUCCESS
        }
        None => run_serve(config).await,
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "startup wiring runs in dependency order; splitting would scatter init sequencing."
)]
async fn run_serve(config: ServeArgs) -> ExitCode {
    if let Err(err) = config.validate() {
        tracing::error!("invalid configuration: {err}");
        return ExitCode::FAILURE;
    }
    tracing::info!("config: {}", config.summary());

    // Egress: the in-process CONNECT proxy every media fetch and yt-dlp goes
    // through. It starts before any HTTP client or the yt-dlp handle exists,
    // so the recorded endpoint is the only proxy those builders install.
    // The handle lives for the whole serve loop; dropping it aborts the
    // accept task.
    let egress = match config.media.egress_config() {
        Ok(egress_config) => match bakawatch_egress::proxy::Proxy::start(egress_config).await {
            Ok(proxy) => proxy,
            Err(err) => {
                tracing::error!("egress proxy failed to start: {err}");
                return ExitCode::FAILURE;
            }
        },
        Err(err) => {
            tracing::error!("invalid egress configuration: {err}");
            return ExitCode::FAILURE;
        }
    };
    if !bakawatch_egress::endpoint::install(egress.local_addr()) {
        tracing::error!("egress endpoint is already installed with a different address");
        return ExitCode::FAILURE;
    }
    tracing::info!("egress: {}", egress.proxy_url());

    let ws_config = bakawatch_api::ws_config::ws_config(
        &config.auth,
        &config.realtime,
        &config.media,
        &config.store,
    );
    // The store: Valkey and the SQL database, both required. A failure to
    // reach either refuses to start.
    let Some(valkey_url) = config
        .store
        .valkey_url
        .clone()
        .filter(|url| !url.trim().is_empty())
    else {
        tracing::error!("STORE__VALKEY_URL is required");
        return ExitCode::FAILURE;
    };
    let store = match bakawatch_store::Store::connect(
        &valkey_url,
        std::time::Duration::from_millis(config.store.valkey_op_timeout_ms),
        &config.store.database_url_resolved(),
    )
    .await
    {
        Ok(store) => store,
        Err(err) => {
            tracing::error!("store unavailable: {err}");
            return ExitCode::FAILURE;
        }
    };
    // yt-dlp degrades: without it the media-check route stays unmounted.
    let ytdlp = match bakawatch_media::ytdlp::YtDlp::build(
        &config.media.ytdlp_config(config.store.valkey_url.clone()),
    )
    .await
    {
        Ok(handle) => Some(handle),
        Err(err) => {
            tracing::warn!("media check disabled: yt-dlp unavailable ({err})");
            None
        }
    };
    let hub =
        bakawatch_realtime::hub::RoomHub::new(store.clone()).with_serve_config(ws_config.clone());
    // The socket resolves each `room:join` against the SQL account rows.
    let ws_state = bakawatch_ws::WsState::new(hub.clone())
        .with_account_resolver(std::sync::Arc::new(SessionAccounts::new(store.clone())));
    // Rate-limit rejection counters (N04): shared by the limited routes
    // (which count each 429) and `/api/health` (which snapshots them).
    let rate_metrics = bakawatch_ratelimit::metrics::RateLimitMetrics::new();
    // yt-dlp resolve-lease reclaim (N05): re-queue abandoned resolves on
    // `media:ytdlp:pending-resolves` every `derivedResolveReclaimIntervalMs`.
    {
        let interval = bakawatch_realtime::resolve::reclaim::reclaim_task_interval(&ws_config);
        let reclaim_store = store.clone();
        let serve_cfg = ws_config.clone();
        bakawatch_media::ytdlp::spawn_reclaim_task_with_shutdown(
            store.clone(),
            interval,
            hub.shutdown_watcher(),
            move |room_id: String, item_id: String| {
                let store = reclaim_store.clone();
                let serve = serve_cfg.clone();
                async move {
                    Box::pin(
                        bakawatch_realtime::resolve::reclaim::handle_abandoned_resolve_live(
                            &store, &serve, room_id, item_id,
                        ),
                    )
                    .await
                }
            },
        );
    }
    {
        // Sweep: candidates from the SQL registry, live Valkey recheck per
        // room, and the socket registry for rooms that still have members.
        let live_registry = hub.registry().clone();
        bakawatch_realtime::room::lifecycle::sweep::spawn_sweep_task_with_shutdown(
            store.clone(),
            std::time::Duration::from_secs(config.realtime.temp_room_sweep_interval_secs),
            hub.shutdown_watcher(),
            move || {
                let registry = live_registry.clone();
                async move { registry.live_rooms().await }
            },
        );
    }
    let api_config = bakawatch_api::config::ApiConfig {
        api: config.api.clone(),
        auth: config.auth.clone(),
        media: config.media.clone(),
    };
    let api = match build_api_router(
        &api_config,
        &ws_config,
        &store,
        ytdlp,
        &hub,
        &rate_metrics,
        bakawatch::openapi::router(),
    ) {
        Ok(api) => api,
        Err(err) => {
            tracing::error!("{err}");
            return ExitCode::FAILURE;
        }
    };
    // The WS route: the session cookie lets a logged-in socket join as its
    // account. It shares the API's origin guard and problem normalizer.
    let ws = bakawatch_ws::router(ws_state)
        .layer(session_layer(&store, config.api.public_domain.as_deref()));
    let mut app = surface(&config.api, api.merge(ws));
    // OTLP browser proxy: same-origin POST `/api/otlp/v1/*` to the
    // collector. Mounted only when the endpoint is set; otherwise 404.
    // Merged after the origin guard, so it stays unguarded like before.
    if let Some(otlp) = bakawatch_api::routes::otlp::router(config.telemetry.otlp_endpoint()) {
        app = app.merge(otlp);
    } else {
        tracing::info!("otlp proxy disabled: TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT unset");
    }
    // Web frontend (SPA): merged LAST so every API route above keeps
    // priority. Release serves the embedded `web/dist` bundle; debug
    // reverse-proxies the Vite dev server (`WEB_DEV_URL`, default
    // `http://127.0.0.1:5173`). Unknown `/api/*` paths stay 404.
    app = app.merge(bakawatch::web::spa_router());
    // One `http.server` span per request (method, route template, status).
    // Layered last so it covers every route above.
    app = app.layer(axum::middleware::from_fn(
        bakawatch_telemetry::http_span::http_span_middleware,
    ));
    let addr = SocketAddr::from(([0, 0, 0, 0], config.port));
    // Logged as a URL so the same line can be pasted into a browser or curl.
    tracing::info!(url = %format!("http://{addr}"), "listening");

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
            hub.drain();
        })
        .await
    {
        tracing::error!(%err, "server error");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
