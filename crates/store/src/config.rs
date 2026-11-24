//! Store-owned settings ([`StoreArgs`]).
//!
//! Precedence, highest first: command-line flag, environment variable,
//! `.env` file, TOML file, the defaults in [`StoreArgs::default`]. The root
//! crate merges the layers (`src/config/loader.rs`) and flattens this struct
//! into `ServeArgs`; nothing here validates cross-field rules.
//!
//! Environment names are the `[store]` TOML keys in upper case under the
//! `STORE__` prefix: `STORE__VALKEY_URL`, `STORE__VALKEY_OP_TIMEOUT_MS`,
//! `STORE__DATABASE_URL`. In a TOML file they are `[store] valkey_url`,
//! `valkey_op_timeout_ms`, `database_url`.

use serde::Deserialize;

/// Valkey and SQL metadata settings: everything [`Store::connect`] needs.
///
/// [`Store::connect`]: crate::store::Store::connect
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct StoreArgs {
    /// Valkey URL. Required: enforced by the root crate's validation (not at
    /// load time) so `admin create` and `--help` work without any store
    /// settings. Must start with `redis://` or `rediss://`.
    pub valkey_url: Option<String>,

    /// Per-operation Valkey bound in ms: a stalled server fails
    /// the one call instead of stalling every handler awaiting Valkey.
    /// Range 1..=60000, enforced by the root crate's validation.
    pub valkey_op_timeout_ms: u64,

    /// SQL metadata database URL (SQLite or Postgres):
    /// `sqlite://data/bakawatch.db` by default (relative to the server
    /// working directory, created with its parent dirs on first start),
    /// or any `postgres://` URL. Accounts, identities, the room registry,
    /// and the audit log live here; sessions, room state, presence, and
    /// everything else stay in Valkey. Other schemes are rejected.
    pub database_url: String,
}

impl Default for StoreArgs {
    fn default() -> Self {
        Self {
            valkey_url: None,
            valkey_op_timeout_ms: 2000,
            database_url: "sqlite://data/bakawatch.db".to_owned(),
        }
    }
}

impl StoreArgs {
    /// `STORE__DATABASE_URL` trimmed (always present: the default fills it).
    #[must_use]
    pub fn database_url_resolved(&self) -> String {
        self.database_url.trim().to_owned()
    }
}
