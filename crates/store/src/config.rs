//! Store-owned settings, as one clap group (`StoreArgs`).
//!
//! Precedence is flag > env > default. The root crate flattens this group
//! into `ServeArgs`; nothing here validates cross-field rules.

use clap::Args;

/// Valkey and SQL metadata settings: everything [`Store::connect`] needs.
///
/// [`Store::connect`]: crate::store::Store::connect
#[derive(Debug, Clone, Args)]
pub struct StoreArgs {
    /// Valkey URL. Required: enforced by the root crate's validation (not by
    /// clap) so `admin create` and `--help` work without any serve env set.
    /// Must start with `redis://` or `rediss://`.
    #[arg(long, env = "VALKEY_URL")]
    pub valkey_url: Option<String>,

    /// Per-operation Valkey bound in ms: a stalled server fails
    /// the one call instead of stalling every handler awaiting Valkey.
    #[arg(long, env = "VALKEY_OP_TIMEOUT_MS", default_value = "2000",
        value_parser = clap::value_parser!(u64).range(1..=60000))]
    pub valkey_op_timeout_ms: u64,

    /// SQL metadata database URL (SQLite or Postgres):
    /// `sqlite://data/bakawatch.db` by default (relative to the server
    /// working directory, created with its parent dirs on first start),
    /// or any `postgres://` URL. Accounts, identities, the room registry,
    /// and the audit log live here; sessions, room state, presence, and
    /// everything else stay in Valkey. Other schemes are rejected.
    #[arg(
        long,
        env = "DATABASE_URL",
        default_value = "sqlite://data/bakawatch.db"
    )]
    pub database_url: String,
}

impl StoreArgs {
    /// `DATABASE_URL` trimmed (always present: clap fills the default).
    #[must_use]
    pub fn database_url_resolved(&self) -> String {
        self.database_url.trim().to_owned()
    }
}
