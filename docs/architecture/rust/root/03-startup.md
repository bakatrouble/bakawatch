# Startup, router assembly and graceful shutdown

Module: `src/main.rs` (the binary; `src/lib.rs` exposes `cli`, `config`,
`error`, `openapi`, `shutdown`, `web`).

Dependencies: `std`, `clap`, `bakawatch_api::{app, config, routes::transport::otlp,
session, ws_config}`, `bakawatch_auth::session::accounts::SessionAccounts`,
`bakawatch_realtime::{config, hub::RoomHub}`, `bakawatch_store::Store`,
`bakawatch_egress`, `bakawatch_media`, `bakawatch_ws`,
`bakawatch_ratelimit::metrics`, `bakawatch_telemetry::{http_span, init}`, and
the crate's own `cli`, `config`, `openapi`, `shutdown`, `web` modules.

## Functions

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `main` | `#[tokio::main] async fn main() -> ExitCode` | Parses `Cli`; resolves the effective serve flags (subcommand `serve` wins; `--config`/`--env-file` fall back to the top-level ones; `admin create` uses the top-level flags); loads config (`eprintln!` + `ExitCode::FAILURE` on error, before any subscriber exists); initializes telemetry; logs `config sources` at debug; dispatches to `run_create` (exit 0) or `run_serve`. | Reads the environment and files; installs the global subscriber; connects nothing until the branch. |
| `run_serve` | `async fn run_serve(config: ServeArgs) -> ExitCode` | `serve_inner` mapped to an exit code. | — |
| `serve_inner` | `async fn serve_inner(config: ServeArgs) -> Result<(), ExitCode>` | The dependency-ordered startup (below). | Starts the egress proxy, connects the store, may start yt-dlp, builds the hub, starts two background tasks, assembles the router, serves until shutdown. |
| `validate_config` | `fn validate_config(config: &ServeArgs) -> Result<(), ExitCode>` | `config.validate()`; logs `invalid configuration: {err}` and returns `FAILURE`. | Log line. |
| `start_egress` | `async fn start_egress(config: &ServeArgs) -> Result<bakawatch_egress::proxy::Proxy, ExitCode>` | `launch_egress` then `install_egress_endpoint`; logs `egress: {url}`. | Starts the in-process proxy and installs its process-wide endpoint. |
| `launch_egress` | `async fn launch_egress(config: &ServeArgs) -> Result<Proxy, ExitCode>` | `config.media.egress_config()` then `Proxy::start`. On error logs `invalid egress configuration` / `egress proxy failed to start` and returns `FAILURE`. | Binds the egress listener; spawns the accept task. |
| `install_egress_endpoint` | `fn install_egress_endpoint(egress: &Proxy) -> Result<(), ExitCode>` | `bakawatch_egress::endpoint::install(local_addr)`; a `false` return means an endpoint is already installed with a different address → error. | Installs a process-wide OnceCell-style endpoint. |
| `open_store` | `async fn open_store(config: &ServeArgs) -> Result<Store, ExitCode>` | `require_valkey_url` + `connect_store`. | Connects Valkey and SQL. |
| `require_valkey_url` | `fn require_valkey_url(config: &ServeArgs) -> Result<String, ExitCode>` | Non-blank `store.valkey_url`, else logs `STORE__VALKEY_URL is required`. | None. |
| `connect_store` | `async fn connect_store(config: &ServeArgs, valkey_url: &str) -> Result<Store, ExitCode>` | `Store::connect(url, Duration::from_millis(valkey_op_timeout_ms), database_url_resolved())`; logs `store unavailable: {err}` and returns `FAILURE`. | Connects both backends; runs migrations as the store does. |
| `build_ytdlp` | `async fn build_ytdlp(config: &ServeArgs) -> Option<YtDlp>` | `YtDlp::build(&media.ytdlp_config(valkey_url))`; on error logs `media check disabled: yt-dlp unavailable` and returns `None` (degraded, server still starts). | Spawns/validates the yt-dlp binary; may connect the Valkey cache. |
| `spawn_resolve_reclaim` | `fn spawn_resolve_reclaim(store: &Store, hub: &RoomHub, ws_config: &WsConfig)` | Interval from `realtime::resolve::reclaim::reclaim_task_interval`; spawns `ytdlp::spawn_reclaim_task_with_shutdown` with the hub's shutdown watch and a closure calling `handle_abandoned_resolve_live(store, serve, room_id, item_id)`. | Background task; re-queues abandoned resolves, may fan snapshots. |
| `spawn_room_sweep` | `fn spawn_room_sweep(store: &Store, hub: &RoomHub, config: &ServeArgs)` | Spawns `realtime::room::lifecycle::sweep::spawn_sweep_task_with_shutdown` every `temp_room_sweep_interval_secs` with a closure returning `registry.live_rooms()`. | Background task; deletes expired temporary rooms. |
| `build_app` | `fn build_app(config: &ServeArgs, ws_config: &WsConfig, store: &Store, ytdlp: Option<YtDlp>, hub: &RoomHub, rate_metrics: &RateLimitMetrics) -> Result<axum::Router, ExitCode>` | Builds `ApiConfig`, calls `build_api_router(..., bakawatch::openapi::router())` (error logged, `FAILURE`); builds the WS router with `WsState::new(hub).with_account_resolver(SessionAccounts)` and layers the session cookie on it; `surface(&api, api.merge(ws))`; merges the OTLP proxy when configured (else logs `otlp proxy disabled`); merges the SPA last; layers the `http.server` span last. | Constructs all handlers and layers; reads `OTEL_EXPORTER_OTLP_*HEADERS` via the OTLP router. |
| `serve_app` | `async fn serve_app(app: axum::Router, addr: SocketAddr, hub: RoomHub) -> Result<(), ExitCode>` | Logs `listening` with the URL, binds `0.0.0.0:{port}`, uses `into_make_service_with_connect_info::<SocketAddr>()` (peer address for rate limits and local-file IP binding), serves with `with_graceful_shutdown(wait_for_shutdown_signal → hub.drain())`. A bind or serve error logs and returns `FAILURE`. | Binds the port; serves; drains sockets on shutdown. |

## Startup sequence

```mermaid
sequenceDiagram
    participant M as main
    participant C as "config::load"
    participant V as "ServeArgs::validate"
    participant T as "telemetry::init"
    participant EG as "egress::Proxy"
    participant ST as "Store"
    participant YT as yt-dlp
    participant HUB as RoomHub
    participant APP as "build_app"
    participant AX as "axum::serve"
    M->>C: load(flags) with TOML, .env, env, flags layers
    alt load error
        C-->>M: ConfigErrors
        M-->>M: eprintln + exit 1
    end
    C-->>M: ServeArgs + redacted report
    M->>T: init(telemetry_config)
    T-->>M: guard (or None when OFF)
    M->>V: validate() (required URLs, ranges, room-creator rule)
    V-->>M: Ok / ConfigError (exit 1)
    M->>EG: Proxy::start(egress_config) + endpoint::install
    EG-->>M: proxy handle (kept for the serve loop)
    M->>ST: Store::connect(valkey_url, op timeout, database_url)
    ST-->>M: Store (Valkey + SQL)
    M->>YT: YtDlp::build (optional, warn on failure)
    M->>HUB: RoomHub::new(store).with_serve_config(ws_config)
    M->>HUB: spawn resolve reclaim + room sweep (shutdown watch)
    M->>APP: build_api_router + ws + surface + otlp + spa + http span
    APP-->>M: Router
    M->>AX: serve(listener, with_connect_info)
    Note over AX: wait_for_shutdown_signal (Ctrl-C or SIGTERM)
    AX->>HUB: hub.drain()
    AX-->>M: graceful stop
    M->>T: drop guard (flush exporters)
    M->>EG: drop proxy (abort accept task)
    M-->>M: ExitCode::SUCCESS
```

Order facts:

1. Configuration loads before the subscriber exists; a load error is written
   straight to stderr.
2. Telemetry installs before any `tracing` call in `serve_inner`
   (`config: {summary}` is the first info line).
3. Egress starts before any HTTP client or the yt-dlp handle exists, so the
   recorded endpoint is the only proxy those builders install.
4. The store connects before the hub and the routers; a store failure refuses
   to start.
5. yt-dlp degrades: without it the media-check route stays unmounted.
6. Background tasks start before the router is built and hold the hub's
   shutdown watch.
7. Router assembly order: `/api` nest → WS route (with its own session layer) →
   origin guard + problem normalizer (`surface`) → OTLP proxy → SPA → the
   `http.server` span layer last (outermost).

## Graceful shutdown

```mermaid
sequenceDiagram
    participant SIG as signal
    participant SH as "shutdown::wait_for_shutdown_signal"
    participant AX as "axum::serve"
    participant HUB as RoomHub
    participant WS as "open sockets"
    SIG->>SH: SIGTERM or Ctrl-C (first wins)
    SH-->>AX: future resolves
    AX->>HUB: drain()
    HUB-->>WS: shutdown watch flips
    WS-->>WS: forwarder exits with 1012 "server draining"
    WS-->>WS: writer sends one Close frame, handshake completes
    AX-->>AX: stop accepting, wait for in-flight requests
    Note over HUB: new upgrades answer 503 while draining
```

`wait_for_shutdown_signal` (`src/shutdown.rs`) selects on SIGTERM (unix) and
Ctrl-C; if the SIGTERM handler cannot be installed it logs a warning and
listens for Ctrl-C only. On non-unix it listens for Ctrl-C.

What drains, in order of ownership: axum stops accepting and resolves in-flight
requests; `hub.drain()` makes every socket close and makes `/api/ready` report
`503` and new upgrades `503`; `serve_inner` returns; `_egress` drops (aborts the
accept task); `main` returns; `_telemetry` drops (flushes and shuts down the
batch exporters).
