//! `admin create` bootstrap command (PLAN §2.10): promote an existing account
//! to site admin, or create one and set its password.
//!
//! Split from `main.rs` to keep it under the 400-line cap. Exit codes: 0
//! success, 1 config or store error, 2 usage error. Prints one result line;
//! the password never appears in output.

use bakasync::cli::admin::{AdminOutcome, TerminalTwicePrompt, ensure_admin, read_password_stdin};
use bakasync_api::auth::local::validate_username;
use bakasync_api::config::ServeConfig;

/// `admin create`: promote an existing account to site admin, or create
/// one. Exit 0 on success, 1 on config/store errors, 2 on usage errors.
/// Prints one result line; the password never appears in output.
pub async fn run_admin_create(username: String, serve: ServeConfig) {
    use std::io::IsTerminal as _;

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
    let store = match bakasync_store::valkey::Store::connect_with_timeout(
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
    let meta = bakasync_store::sql::SqlStore::connect(&serve.database_url_resolved(), store)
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
