# Root package (`bakawatch`) — binary wiring

Paths: `src/` with the package manifest `Cargo.toml` at the repository root.
Package `bakawatch`, version 0.1.0.

The root package is the binary and a small library. It owns the CLI, the layered
configuration, startup order, router assembly, graceful shutdown, the SPA
router, the embedded API documents and the crate-wide error type. Everything
else lives in `crates/*`.

## Files

| File | Contents |
| --- | --- |
| [01-config.md](01-config.md) | `config/mod.rs` (`ServeArgs`, cross-field validation), `config/loader.rs` (rune-config layers, env mapping, redacted report), `config/flags.rs` (clap surface → overrides) |
| [02-cli.md](02-cli.md) | `cli/mod.rs` (`Cli`, `Commands`, `AdminCommand`), `cli/admin/create.rs` (`admin create` handler); CLI command reference |
| [03-startup.md](03-startup.md) | `main.rs`: startup sequence, background tasks, router assembly, graceful shutdown, plus the startup sequence diagram |
| [04-web-openapi.md](04-web-openapi.md) | `web.rs` (SPA), `openapi.rs` (embedded documents), `shutdown.rs`, `error.rs`, `lib.rs` |

## Startup at a glance

```mermaid
sequenceDiagram
    participant OS as process
    participant M as main
    participant L as "config::load"
    participant T as "telemetry::init"
    participant E as "egress::Proxy"
    participant DB as "Store"
    participant H as RoomHub
    participant R as "router assembly"
    participant AX as "axum::serve"
    OS->>M: bakawatch [serve|admin create]
    M->>L: load(flags)
    L-->>M: ServeArgs + source report
    M->>T: init(telemetry_config)
    alt admin create
        M->>DB: Store::connect
        M->>DB: ensure_admin(username)
        M-->>OS: exit 0/1/2
    else serve
        M->>M: validate_config
        M->>E: Proxy::start + install endpoint
        M->>DB: Store::connect(valkey, sql)
        M->>H: RoomHub::new(store).with_serve_config
        M->>M: spawn resolve reclaim + room sweep
        M->>R: build_api_router + ws + otlp + spa
        M->>AX: serve with connect info
        AX->>AX: wait_for_shutdown_signal then hub.drain()
        AX-->>OS: graceful stop
    end
```

The full diagram with every layer and task is in
[03-startup.md](03-startup.md).

## Module map

```mermaid
flowchart TD
    main["main.rs (binary)"] --> cli["cli/mod.rs"]
    main --> config["config/mod.rs"]
    main --> openapi["openapi.rs"]
    main --> web["web.rs"]
    main --> shutdown["shutdown.rs"]
    cli --> create["cli/admin/create.rs"]
    cli --> flags["config/flags.rs"]
    config --> flags
    config --> loader["config/loader.rs"]
    lib["lib.rs"] --> cli
    lib --> config
    lib --> error["error.rs"]
    lib --> openapi
    lib --> shutdown
    lib --> web
```

## CLI commands

| Command | Effect |
| --- | --- |
| `bakawatch` | Serve with the top-level flags. |
| `bakawatch serve [flags]` | Serve explicitly; `serve`-level `--config`/`--env-file` win over the top-level ones (value flags keep the subcommand authoritative). |
| `bakawatch admin create <username>` | Promote an existing account to site admin, or create one (password prompted twice on a terminal, one line from piped stdin). Exit 0 success, 1 config/store error, 2 usage. |

Configuration layers, highest precedence first: flags, environment, `.env`
file (only when selected), TOML file (only when selected, or `./config.toml`
when it exists), crate defaults. See [`../../../../docs/configuration.md`](../../../../docs/configuration.md)
for the existing setting reference.

## Workers seen

| File | Function | Task |
| --- | --- | --- |
| `src/main.rs` | `launch_egress` | Starts the in-process CONNECT egress proxy (`bakawatch_egress::proxy::Proxy::start`), which owns an accept task for the life of the process. |
| `src/main.rs` | `spawn_resolve_reclaim` | `bakawatch_media::ytdlp::spawn_reclaim_task_with_shutdown`: periodic reclaim of abandoned resolve leases, observing the hub's shutdown watch. |
| `src/main.rs` | `spawn_room_sweep` | `bakawatch_realtime::room::lifecycle::sweep::spawn_sweep_task_with_shutdown`: periodic temporary-room sweep, observing the hub's shutdown watch. |
| `src/main.rs` | `build_app` (via `announce_join` in ws) | Room ticker tasks are started by `bakawatch_realtime::hub::ticker::ensure_started` on the first join of a room. |
| `src/main.rs` | `serve_app` | `axum::serve` with `with_graceful_shutdown`; per-connection tasks are axum's. |
