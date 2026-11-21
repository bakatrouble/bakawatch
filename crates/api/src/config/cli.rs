//! Top-level CLI shape: `serve` (default) and `admin create <username>`.

use clap::{Parser, Subcommand};

use super::serve::ServeConfig;

/// `bakasync` with no subcommand serves; `serve` and `admin create` are explicit.
#[derive(Debug, Parser)]
#[command(name = "bakasync", version, about = "bakasync room-sync server")]
pub struct Cli {
    /// Explicit subcommand. `None` means `serve` with the flags below.
    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Serve settings as top-level flags, used when no subcommand is given.
    #[command(flatten)]
    pub serve: ServeConfig,
}

#[derive(Debug, Clone, Subcommand)]
pub enum Commands {
    /// Run the server.
    Serve(Box<ServeConfig>),
    /// Admin operations (bootstrap only; see PLAN §2.10).
    Admin {
        #[command(subcommand)]
        cmd: AdminCommand,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum AdminCommand {
    /// Promote an existing account, or create one and prompt for a password.
    ///
    /// Reads the password twice from the terminal (no echo). When stdin is
    /// not a terminal (piped input, for automation), reads one password
    /// line from stdin instead.
    Create {
        /// Username to create or promote.
        username: String,
    },
}

/// Strict boolean parser: only `"true"`/`"false"`, case-insensitive.
///
/// Surrounding whitespace is trimmed (env values, not CLI flags, are the
/// usual source). Anything else is a parse error — clap's BoolishValueParser
/// is deliberately not used because it accepts `yes`/`1`/`on`/etc.
pub fn parse_bool_strict(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("must be \"true\" or \"false\", got {raw:?}")),
    }
}
