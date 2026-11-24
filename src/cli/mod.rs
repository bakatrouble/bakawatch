//! Top-level CLI shape: `serve` (default) and `admin create <username>`.
//!
//! The serve settings themselves live in [`crate::config`]: one clap group
//! per owning crate, flattened into [`ServeArgs`].

pub mod admin;

use clap::{Parser, Subcommand};

use crate::config::ServeArgs;

/// `bakawatch` with no subcommand serves; `serve` and `admin create` are explicit.
#[derive(Debug, Parser)]
#[command(name = "bakawatch", version, about = "bakawatch room-sync server")]
pub struct Cli {
    /// Explicit subcommand. `None` means `serve` with the flags below.
    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Serve settings as top-level flags, used when no subcommand is given.
    #[command(flatten)]
    pub serve: ServeArgs,
}

#[derive(Debug, Clone, Subcommand)]
pub enum Commands {
    /// Run the server.
    Serve(Box<ServeArgs>),
    /// Admin operations (bootstrap only).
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
