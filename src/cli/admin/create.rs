//! `admin create` bootstrap: promote an existing account
//! to site admin, or create one and set its password.
//!
//! The `create` subcommand handler: config checks, store connection, and
//! the terminal or piped password source. The decision logic is in
//! [`ensure_admin`](bakawatch_auth::admin::create::ensure_admin).
//! Exit codes: 0 success, 1 config or store error,
//! 2 usage error. Prints one result line; the password never appears in
//! output.

use bakawatch_auth::admin::create::{
    AdminOutcome, TerminalTwicePrompt, ensure_admin, read_password_stdin,
};
use bakawatch_auth::local::validate_username;

use crate::config::ServeArgs;

/// `admin create`: promote an existing account to site admin, or create
/// one. Exit 0 on success, 1 on config/store errors, 2 on usage errors.
/// Prints one result line; the password never appears in output.
pub async fn run_create(username: String, serve: ServeArgs) {
    use std::io::IsTerminal as _;

    struct StdinLine;
    impl bakawatch_auth::admin::create::PasswordReader for StdinLine {
        fn read_password(&self) -> Result<String, bakawatch_auth::admin::create::AdminError> {
            read_password_stdin()
        }
    }

    // Usage is checked before touching config or the store.
    if let Err(err) = validate_username(&username) {
        eprintln!("admin create: invalid username: {err}");
        std::process::exit(2);
    }
    let url = serve
        .store
        .valkey_url
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            eprintln!("admin create: VALKEY_URL is required");
            std::process::exit(1);
        });
    // Accounts live in the SQL metadata backend (SQLite or Postgres); the CLI
    // writes the same metadata backend the server reads. `Store::connect`
    // checks the Valkey URL scheme and connects both backends; a bad URL or
    // an unreachable backend is a config error.
    let store = bakawatch_store::Store::connect(
        url,
        std::time::Duration::from_millis(serve.store.valkey_op_timeout_ms),
        &serve.store.database_url_resolved(),
    )
    .await
    .unwrap_or_else(|err| {
        eprintln!("admin create: store unavailable: {err}");
        std::process::exit(1)
    });

    // A non-terminal stdin means piped input for automation: one password
    // line, no second prompt. A terminal gets the no-echo double prompt.
    let outcome = if std::io::stdin().is_terminal() {
        ensure_admin(
            &store.admin,
            &TerminalTwicePrompt,
            &username,
            serve.auth.password_min_length,
        )
        .await
    } else {
        ensure_admin(
            &store.admin,
            &StdinLine,
            &username,
            serve.auth.password_min_length,
        )
        .await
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
