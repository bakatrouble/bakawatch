# CLI: shape and `admin create`

Modules: `src/cli/mod.rs`, `src/cli/admin/mod.rs`, `src/cli/admin/create.rs`.

| Module | Dependencies |
| --- | --- |
| `cli/mod.rs` | `clap::{Parser, Subcommand}`, `crate::config::ServeFlags` |
| `cli/admin/mod.rs` | `cli/admin/create` only |
| `cli/admin/create.rs` | `bakawatch_auth::admin::create`, `bakawatch_auth::local::validate_username`, `bakawatch_store::Store`, `crate::config::ServeArgs`, `std::io::IsTerminal` |

## `cli/mod.rs` — clap shape

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `Cli` | `#[derive(Debug, Parser)] #[command(name = "bakawatch", version, about = "bakawatch room-sync server")] pub struct` | `command: Option<Commands>` (explicit subcommand; `None` means serve) and `serve: ServeFlags` (flattened top-level flags). | Clap exits with code 2 on parse errors. |
| `Commands` | `#[derive(Debug, Clone, Subcommand)] pub enum` | `Serve(Box<ServeFlags>)`, `Admin { cmd: AdminCommand }`. | — |
| `AdminCommand` | `#[derive(Debug, Clone, PartialEq, Eq, Subcommand)] pub enum` | Only `Create { username: String }`: promote an existing account or create one. Doc text: reads the password twice from the terminal (no echo); with non-terminal stdin reads one line instead. | — |

## `cli/admin/mod.rs`

`pub mod create;` only.

## `cli/admin/create.rs` — the `admin create` handler

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `run_create` | `pub async fn run_create(username: String, serve: ServeArgs)` | Usage check first (`validate_username`, exit 2 on failure), then the required `STORE__VALKEY_URL` (exit 1), then `Store::connect` (exit 1). Picks the password source by `std::io::stdin().is_terminal()`: `TerminalTwicePrompt` on a terminal, `StdinLine` (one line) for piped input. Calls `ensure_admin(store, reader, username, serve.auth.password_min_length)` and prints one result line; on error prints `admin create: {message}` and exits with `err.exit_code()` (1 or 2). | Connects Valkey + SQL; reads the terminal or stdin; SQL writes including a SQL `audits` row; `std::process::exit` on any failure. The password never appears in output. |
| `StdinLine` | local `struct`, `impl PasswordReader` | `read_password` → `read_password_stdin()`. | Reads stdin. |

The decision logic (`ensure_admin`, `TerminalTwicePrompt`,
`read_password_stdin`, audit entries) is in
`crates/auth/src/admin/create.rs`; see
[`../auth/04-session-admin.md`](../auth/04-session-admin.md).

```mermaid
flowchart TD
    A["bakawatch admin create <username>"] --> B{"username valid?"}
    B -- no --> X2["stderr + exit 2"]
    B -- yes --> C{"STORE__VALKEY_URL set?"}
    C -- no --> X1["stderr + exit 1"]
    C -- yes --> D["Store::connect (Valkey + SQL)"]
    D -- error --> X1
    D -- ok --> E{"stdin is a terminal?"}
    E -- yes --> F["TerminalTwicePrompt (twice, no echo)"]
    E -- no --> G["read_password_stdin (one line)"]
    F --> H["ensure_admin"]
    G --> H
    H -- existing account --> I["promote + audit admin.promote"]
    H -- new account --> J["hash + create + audit admin.create"]
    I --> K["print result, exit 0"]
    J --> K
    H -- error --> X["stderr + exit 1 or 2"]
```

## CLI reference

```
bakawatch [FLAGS]                       # serve
bakawatch serve [FLAGS]                 # serve, explicit
bakawatch admin create <USERNAME> [FLAGS]  # top-level serve flags still apply
```

- With no subcommand, the top-level flags are the serve settings.
- With `serve`, the subcommand's `--config`/`--env-file` win unless absent, in
  which case the top-level selectors are used (`src/main.rs`); value flags keep
  the subcommand level authoritative.
- With `admin create`, the top-level serve flags supply the store URLs,
  `--password-min-length`, and the log filter; telemetry is initialized before
  the branch, so the CLI also logs through the same subscriber.
- Exit codes: `0` success, `1` configuration/store/startup failure, `2` clap
  parse error or `AdminError::Usage` (bad username, password mismatch, password
  too short).
