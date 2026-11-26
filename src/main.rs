use std::net::SocketAddr;
use std::process::ExitCode;

use clap::Parser;

use bakawatch_api::app::{build_api_router, surface};
use bakawatch_api::session::session_layer;
use bakawatch_auth::session::accounts::SessionAccounts;
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_store::Store;

use bakawatch::cli::admin::create::run_create;
use bakawatch::cli::{AdminCommand, Cli};
use bakawatch::config::ServeArgs;
use bakawatch::shutdown::wait_for_shutdown_signal;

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

async fn run_serve(config: ServeArgs) -> ExitCode {
    match serve_inner(config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}

/// Validate the configuration, bring every subsystem up in dependency order,
/// and serve until shutdown. Any startup failure maps to the exit code.
async fn serve_inner(config: ServeArgs) -> Result<(), ExitCode> {
    validate_config(&config)?;
    tracing::info!("config: {}", config.summary());

    // Egress: the in-process CONNECT proxy every media fetch and yt-dlp goes
    // through. It starts before any HTTP client or the yt-dlp handle exists,
    // so the recorded endpoint is the only proxy those builders install.
    // The handle lives for the whole serve loop; dropping it aborts the
    // accept task.
    let _egress = start_egress(&config).await?;

    let ws_config = bakawatch_api::ws_config::ws_config(
        &config.auth,
        &config.realtime,
        &config.media,
        &config.store,
    );
    // The store: Valkey and the SQL database, both required. A failure to
    // reach either refuses to start.
    let store = open_store(&config).await?;
    // yt-dlp degrades: without it the media-check route stays unmounted.
    let ytdlp = build_ytdlp(&config).await;
    let hub =
        bakawatch_realtime::hub::RoomHub::new(store.clone()).with_serve_config(ws_config.clone());
    // Rate-limit rejection counters (N04): shared by the limited routes
    // (which count each 429) and `/api/health` (which snapshots them).
    let rate_metrics = bakawatch_ratelimit::metrics::RateLimitMetrics::new();
    spawn_resolve_reclaim(&store, &hub, &ws_config);
    spawn_room_sweep(&store, &hub, &config);
    spawn_owner_prune(&store, &hub, &ws_config);

    let app = build_app(&config, &ws_config, &store, ytdlp, &hub, &rate_metrics)?;
    let addr = SocketAddr::from(([0, 0, 0, 0], config.port));
    serve_app(app, addr, hub).await
}

fn validate_config(config: &ServeArgs) -> Result<(), ExitCode> {
    match config.validate() {
        Ok(()) => Ok(()),
        Err(err) => {
            tracing::error!("invalid configuration: {err}");
            Err(ExitCode::FAILURE)
        }
    }
}

/// Start the egress proxy and install its process-wide endpoint.
async fn start_egress(config: &ServeArgs) -> Result<bakawatch_egress::proxy::Proxy, ExitCode> {
    let egress = launch_egress(config).await?;
    install_egress_endpoint(&egress)?;
    tracing::info!("egress: {}", egress.proxy_url());
    Ok(egress)
}

async fn launch_egress(config: &ServeArgs) -> Result<bakawatch_egress::proxy::Proxy, ExitCode> {
    let egress_config = config.media.egress_config().map_err(|err| {
        tracing::error!("invalid egress configuration: {err}");
        ExitCode::FAILURE
    })?;
    bakawatch_egress::proxy::Proxy::start(egress_config)
        .await
        .map_err(|err| {
            tracing::error!("egress proxy failed to start: {err}");
            ExitCode::FAILURE
        })
}

fn install_egress_endpoint(egress: &bakawatch_egress::proxy::Proxy) -> Result<(), ExitCode> {
    if bakawatch_egress::endpoint::install(egress.local_addr()) {
        return Ok(());
    }
    tracing::error!("egress endpoint is already installed with a different address");
    Err(ExitCode::FAILURE)
}

async fn open_store(config: &ServeArgs) -> Result<Store, ExitCode> {
    let valkey_url = require_valkey_url(config)?;
    connect_store(config, &valkey_url).await
}

fn require_valkey_url(config: &ServeArgs) -> Result<String, ExitCode> {
    config
        .store
        .valkey_url
        .clone()
        .filter(|url| !url.trim().is_empty())
        .ok_or_else(|| {
            tracing::error!("STORE__VALKEY_URL is required");
            ExitCode::FAILURE
        })
}

async fn connect_store(config: &ServeArgs, valkey_url: &str) -> Result<Store, ExitCode> {
    Store::connect(
        valkey_url,
        std::time::Duration::from_millis(config.store.valkey_op_timeout_ms),
        &config.store.database_url_resolved(),
    )
    .await
    .map_err(|err| {
        tracing::error!("store unavailable: {err}");
        ExitCode::FAILURE
    })
}

async fn build_ytdlp(config: &ServeArgs) -> Option<bakawatch_media::ytdlp::YtDlp> {
    let ytdlp_config = config.media.ytdlp_config(config.store.valkey_url.clone());
    match bakawatch_media::ytdlp::YtDlp::build(&ytdlp_config).await {
        Ok(handle) => Some(handle),
        Err(err) => {
            tracing::warn!("media check disabled: yt-dlp unavailable ({err})");
            None
        }
    }
}

/// yt-dlp resolve-lease reclaim (N05): re-queue abandoned resolves on
/// `media:ytdlp:pending-resolves` every `derivedResolveReclaimIntervalMs`.
fn spawn_resolve_reclaim(store: &Store, hub: &RoomHub, ws_config: &WsConfig) {
    let interval = bakawatch_realtime::resolve::reclaim::reclaim_task_interval(ws_config);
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

/// Sweep: candidates from the SQL registry, live Valkey recheck per room, and
/// the socket registry for rooms that still have members.
/// Owner succession: settle rooms whose owner left and whose grace ran out.
fn spawn_owner_prune(store: &Store, hub: &RoomHub, ws_config: &WsConfig) {
    // The task stops on the shutdown watch; its handle is not awaited.
    let _prune_task = bakawatch_realtime::room::lifecycle::prune::spawn_prune_task_with_shutdown(
        store.clone(),
        bakawatch_realtime::room::lifecycle::prune::PRUNE_PASS_INTERVAL,
        hub.shutdown_watcher(),
        ws_config.room_action_log_limit,
    );
}

fn spawn_room_sweep(store: &Store, hub: &RoomHub, config: &ServeArgs) {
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

fn build_app(
    config: &ServeArgs,
    ws_config: &WsConfig,
    store: &Store,
    ytdlp: Option<bakawatch_media::ytdlp::YtDlp>,
    hub: &RoomHub,
    rate_metrics: &bakawatch_ratelimit::metrics::RateLimitMetrics,
) -> Result<axum::Router, ExitCode> {
    let api_config = bakawatch_api::config::ApiConfig {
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
        bakawatch::openapi::router(),
    )
    .map_err(|err| {
        tracing::error!("{err}");
        ExitCode::FAILURE
    })?;
    // The WS route: the session cookie lets a logged-in socket join as its
    // account. It shares the API's origin guard and problem normalizer.
    let ws_state = bakawatch_ws::WsState::new(hub.clone())
        .with_account_resolver(std::sync::Arc::new(SessionAccounts::new(store.clone())));
    let ws = bakawatch_ws::router(ws_state)
        .layer(session_layer(store, config.api.public_domain.as_deref()));
    let mut app = surface(&config.api, api.merge(ws));
    // OTLP browser proxy: same-origin POST `/api/otlp/v1/*` to the
    // collector. Mounted only when the endpoint is set; otherwise 404.
    // Merged after the origin guard, so it stays unguarded like before.
    match bakawatch_api::routes::otlp::router(config.telemetry.otlp_endpoint()) {
        Some(otlp) => app = app.merge(otlp),
        None => {
            tracing::info!("otlp proxy disabled: TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT unset");
        }
    }
    // Web frontend (SPA): merged LAST so every API route above keeps
    // priority. Release serves the embedded `web/dist` bundle; debug
    // reverse-proxies the Vite dev server (`WEB_DEV_URL`, default
    // `http://127.0.0.1:5173`). Unknown `/api/*` paths stay 404.
    app = app.merge(bakawatch::web::spa_router());
    // One `http.server` span per request (method, route template, status).
    // Layered last so it covers every route above.
    Ok(app.layer(axum::middleware::from_fn(
        bakawatch_telemetry::http_span::http_span_middleware,
    )))
}

async fn serve_app(app: axum::Router, addr: SocketAddr, hub: RoomHub) -> Result<(), ExitCode> {
    // Logged as a URL so the same line can be pasted into a browser or curl.
    tracing::info!(url = %format!("http://{addr}"), "listening");
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|err| {
        tracing::error!(%err, %addr, "failed to bind listener");
        ExitCode::FAILURE
    })?;
    // `into_make_service_with_connect_info` feeds the peer address to the
    // rate-limit extractors and to the local-file IP bind (fail-closed when
    // absent, so production must provide it).
    let svc = app.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, svc)
        .with_graceful_shutdown(async move {
            wait_for_shutdown_signal().await;
            // Drain-aware: every socket closes with a close frame.
            hub.drain();
        })
        .await
        .map_err(|err| {
            tracing::error!(%err, "server error");
            ExitCode::FAILURE
        })
}
