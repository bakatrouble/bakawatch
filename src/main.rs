use std::net::SocketAddr;

use clap::Parser;

use bakasync::config::{AdminCommand, Cli, Commands, ServeConfig};

#[tokio::main]
async fn main() {
    // Load `.env` before parsing configuration (no-op when the file is absent).
    let _ = dotenvy::dotenv();

    // clap exits non-zero itself on parse errors (exit code 2).
    let cli = Cli::parse();
    // Telemetry owns the subscriber (base fmt output always; OTel layers only
    // when OTEL_EXPORTER_OTLP_ENDPOINT is set). Installed once, before any
    // log line. The guard flushes the batch exporters on shutdown.
    let _telemetry = bakasync::telemetry::init(&cli.serve);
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

/// `admin create`: promote an existing account to site admin, or create
/// one. Exit 0 on success, 1 on config/store errors, 2 on usage errors.
/// Prints one result line; the password never appears in output.
async fn run_admin_create(username: String, serve: ServeConfig) {
    use std::io::IsTerminal as _;

    use bakasync::auth::local::validate_username;
    use bakasync::cli::admin::{
        AdminOutcome, TerminalTwicePrompt, ensure_admin, read_password_stdin,
    };

    // Usage is checked before touching config or the store.
    if let Err(err) = validate_username(&username) {
        eprintln!("admin create: invalid username: {err}");
        std::process::exit(2);
    }
    let url = serve
        .valkey_url
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            eprintln!("admin create: VALKEY_URL is required");
            std::process::exit(1);
        });
    // `Store::connect` re-checks the scheme; a bad URL is a config error.
    let store = match bakasync::storage::valkey::Store::connect_with_timeout(
        url,
        std::time::Duration::from_millis(serve.valkey_op_timeout_ms),
    )
    .await
    {
        Ok(store) => store,
        Err(err) => {
            eprintln!("admin create: valkey connect failed: {err}");
            std::process::exit(1);
        }
    };
    // Accounts live in the SQL metadata backend (SYNC-163 SQLite,
    // SYNC-165 Postgres); the CLI writes the same metadata backend the
    // server reads.
    let meta = bakasync::storage::sql::SqlStore::connect(&serve.database_url_resolved(), store)
        .await
        .unwrap_or_else(|err| {
            eprintln!("admin create: metadata database unavailable: {err}");
            std::process::exit(1)
        });

    struct StdinLine;
    impl bakasync::cli::admin::PasswordReader for StdinLine {
        fn read_password(&self) -> Result<String, bakasync::cli::admin::AdminError> {
            read_password_stdin()
        }
    }

    // A non-terminal stdin means piped input for automation: one password
    // line, no second prompt. A terminal gets the no-echo double prompt.
    let outcome = if std::io::stdin().is_terminal() {
        ensure_admin(
            &meta,
            &TerminalTwicePrompt,
            &username,
            serve.password_min_length,
        )
        .await
    } else {
        ensure_admin(&meta, &StdinLine, &username, serve.password_min_length).await
    };
    match outcome {
        Ok(AdminOutcome::Promoted) => println!("admin {username}: promoted to admin"),
        Ok(AdminOutcome::Created) => println!("admin {username}: created as admin"),
        Err(err) => {
            eprintln!("admin create: {}", err.message());
            std::process::exit(err.exit_code());
        }
    }
}

async fn run_serve(mut config: ServeConfig) {
    config.normalize();
    if let Err(err) = config.validate() {
        tracing::error!("invalid configuration: {err}");
        std::process::exit(1);
    }
    tracing::info!("config: {}", config.summary());

    let ws_state = bakasync::ws::WsState::new().with_serve_config(config.clone());
    // Best-effort Valkey handle for /api/health and /api/ready: a failed
    // connect logs and degrades (probes report Valkey down) instead of
    // refusing to start. The URL itself is required (validated above).
    let store = match &config.valkey_url {
        Some(url) => match bakasync::storage::valkey::Store::connect_with_timeout(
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
        Some(store) => bakasync::ws::RoomBackend::live(store),
        None => bakasync::ws::RoomBackend::disabled(),
    });
    // Rate-limit rejection counters (N04): shared by the limited routes
    // (which count each 429) and /api/health (which snapshots them).
    let rate_metrics = bakasync::ratelimit::RateLimitMetrics::new();
    // yt-dlp handle, built once (N04): the media resolver and /api/health
    // share this handle, so the health statistics block is live. Without it
    // the media-check route stays unmounted and health reports null.
    let ytdlp = match bakasync::media::ytdlp::YtDlp::build(
        &bakasync::media::ytdlp::YtDlpConfig::from_serve(&config),
    )
    .await
    {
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
            let serve_cfg = config.clone();
            let interval = bakasync::realtime::playlist_reclaim::reclaim_task_interval(&serve_cfg);
            let leases = live.clone();
            bakasync::media::ytdlp::spawn_reclaim_task_with_shutdown(
                live.clone(),
                interval,
                ws_state.shutdown_watcher(),
                move |room_id: String, item_id: String| {
                    let store = leases.clone();
                    let serve = serve_cfg.clone();
                    async move {
                        bakasync::realtime::playlist_reclaim::handle_abandoned_resolve_live(
                            &store, &serve, room_id, item_id,
                        )
                        .await
                    }
                },
            );
        }
    }
    let health_state =
        bakasync::rest::HealthState::live(store.clone(), ws_state.clone(), ytdlp.clone())
            .with_rate_metrics(rate_metrics.clone());
    let mut app = bakasync::rest::health::router(health_state)
        .merge(bakasync::openapi::router())
        .merge(bakasync::ws::router(ws_state.clone()));
    // Media proxy (T20): needs Valkey for its 7 d sliding token keys. Without
    // a store the route stays unmounted and token fetches 404 at the router.
    // (Cloned: the auth mount below needs the handle too.)
    if let Some(store) = store.clone() {
        let fanout = ws_state.fanout().clone();
        let metrics = rate_metrics.clone();
        match bakasync::rest::proxy::router_with_metrics(store, &config, fanout, metrics) {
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
    app = app.merge(bakasync::rest::thumbnails::router());
    // Local upload (T22): always 410; the provider browser holds the File.
    app = app.merge(bakasync::rest::local::router());
    // Media check (T22): SSRF-gated playability probe, 10/min per IP. The
    // check path never mints proxy tokens. Needs yt-dlp for non-native
    // URLs; without the shared handle the route stays unmounted (health
    // still reports the outage). (Built above and shared with /api/health.)
    // A missing handle was already warned about at build time.
    if let Some(handle) = ytdlp {
        match bakasync::rest::media_check::production_router_with_metrics(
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
            let meta = bakasync::storage::sql::SqlStore::connect(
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
                bakasync::realtime::sweep::spawn_sweep_task_with_shutdown(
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
            let session_layer =
                bakasync::auth::sessions::session_layer(&store, config.public_domain.as_deref());
            let auth_state = bakasync::rest::auth::AuthState::new(meta.clone(), (&config).into());
            let me_state = bakasync::rest::me::MeState::new(meta.clone(), (&config).into());
            let my_rooms_state = bakasync::rest::my_rooms::MyRoomsState::new(meta.clone());
            let password_state = bakasync::rest::account_routes::PasswordState::new(
                meta.clone(),
                bakasync::auth::sessions::ValkeySessionStore::new(store.clone()),
                (&config).into(),
            );
            let oidc_state =
                bakasync::rest::oidc_routes::OidcState::new(meta.clone(), (&config).into());
            let rooms_state = bakasync::rest::rooms::RoomsState::new(store.clone(), meta.clone())
                .with_ws(ws_state.clone());
            let playlist_state = bakasync::rest::playlist::PlaylistState::new(
                store.clone(),
                meta.clone(),
                config.clone(),
            )
            .with_ws(ws_state.clone());
            let admin_state = bakasync::rest::admin::AdminState::new(
                meta.clone(),
                bakasync::auth::sessions::ValkeySessionStore::new(store.clone()),
            );
            // Local-file range route (L01): needs the store for caps, meta,
            // and blocks; fan-out + pending + providers come from WS state.
            if let Some(local_range) = bakasync::rest::local_range::LocalRangeState::live(&ws_state)
            {
                app = app.merge(bakasync::rest::local_range::router(local_range.clone()));
                app = app.merge(bakasync::rest::local_hls::router(local_range));
            }
            app = app
                .merge(bakasync::rest::auth::router(auth_state))
                .merge(bakasync::rest::me::router(me_state))
                .merge(bakasync::rest::my_rooms::router(my_rooms_state))
                .merge(bakasync::rest::account_routes::router(password_state))
                .merge(bakasync::rest::oidc_routes::router(oidc_state))
                .merge(bakasync::rest::rooms::router(rooms_state))
                .merge(bakasync::rest::playlist::router(playlist_state))
                .merge(bakasync::rest::admin::router(admin_state.clone()))
                .merge(bakasync::rest::admin_rooms::router(admin_state))
                .layer(session_layer);
        }
        None => tracing::warn!("auth routes disabled: valkey unavailable at startup"),
    };
    // CSRF origin guard (SYNC-113): rejects cross-origin POST/PUT/PATCH/
    // DELETE by Origin (Referer fallback) before session Valkey I/O.
    // Layered here it wraps every route merged so far (health, WS, proxy,
    // auth, rooms, admin). The OTLP proxy (merged below) and the SPA stay
    // outside; WS (GET) and OTLP paths are exempt inside the guard anyway.
    let origin_guard = bakasync::rest::origin_guard::OriginGuard::from_public_domain(
        config.public_domain.as_deref(),
    );
    app = app.layer(axum::middleware::from_fn_with_state(
        origin_guard,
        bakasync::rest::origin_guard::guard_middleware,
    ));
    // OTLP browser proxy (SYNC-100): same-origin POST /api/otlp/v1/* to the
    // collector. Mounted only when the endpoint is set; otherwise 404.
    match bakasync::rest::otlp::router(&config) {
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
        bakasync::http_problem::PROBLEM_EXEMPT_PATHS,
        bakasync::http_problem::problem_normalizer,
    ));
    // One `http.server` span per request (method, route template, status).
    // Layered last so it covers every route above.
    app = app.layer(axum::middleware::from_fn(
        bakasync::telemetry::http_span_middleware,
    ));
    let addr = SocketAddr::from(([0, 0, 0, 0], config.port));
    tracing::info!(%addr, "listening");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind listener");
    // `into_make_service_with_connect_info` feeds the peer address to the
    // rate-limit extractors and to the local-file IP bind (fail-closed when
    // absent, so production must provide it).
    let svc = app.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, svc)
        .with_graceful_shutdown(async move {
            wait_for_shutdown_signal().await;
            // Drain-aware: every socket closes with a close frame (PLAN §2.2).
            ws_state.drain();
        })
        .await
        .expect("serve");
}

/// First of Ctrl-C (always) or SIGTERM (unix): the container stop signal.
/// SIGTERM arrives without a terminal, so a Ctrl-C-only listener would hang
/// past the orchestrator's kill grace period and die uncleanly.
async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate()).expect("SIGTERM handler installs");
        tokio::select! {
            _ = terminate.recv() => {},
            _ = tokio::signal::ctrl_c() => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod tests {
    use super::wait_for_shutdown_signal;

    /// SIGTERM to this process resolves the shutdown future (manual path:
    /// `kill -TERM <pid>` against a running server, then sockets drain).
    #[cfg(unix)]
    #[tokio::test]
    async fn sigterm_resolves_shutdown_signal() {
        let waiter = tokio::spawn(wait_for_shutdown_signal());
        // Let the spawned future install its signal handlers first: an
        // earlier SIGTERM would hit the default disposition and kill us.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let status = std::process::Command::new("kill")
            .args(["-TERM", &std::process::id().to_string()])
            .status()
            .expect("kill runs");
        assert!(status.success(), "SIGTERM delivery failed");
        tokio::time::timeout(std::time::Duration::from_secs(5), waiter)
            .await
            .expect("SIGTERM must resolve the shutdown future")
            .expect("waiter joins");
    }
}
