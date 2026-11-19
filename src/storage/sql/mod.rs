//! SQLite metadata backend over SeaORM (SYNC-163).
//!
//! [`SqlStore`] implements the four storage traits ([`AccountRepo`],
//! [`IdentityRepo`], [`RoomRegistry`], [`AuditLog`]) against SQLite, plus
//! the finer-grained account traits the handlers need ([`AccountStore`],
//! [`OidcStore`], [`OidcLinkStore`],
//! [`PasswordStore`], [`AdminBackend`], the CLI [`AdminStore`]). The
//! ephemeral halves — login throttle, the session index, session
//! records, room state, previews, media — stay in Valkey through the
//! inner [`Store`], exactly like the rest of the server.
//!
//! The server builds one [`SqlStore`] in `run_serve` (and one in
//! `run_admin_create`) and passes it to every metadata state; the choice
//! of SQL over Valkey lives in that one construction site.
//!
//! [`AccountRepo`]: super::AccountRepo
//! [`IdentityRepo`]: super::IdentityRepo
//! [`RoomRegistry`]: super::RoomRegistry
//! [`AuditLog`]: super::AuditLog
//! [`AccountStore`]: crate::auth::accounts::AccountStore
//! [`OidcStore`]: crate::auth::oidc_identity::OidcStore
//! [`OidcLinkStore`]: crate::auth::oidc_link::OidcLinkStore
//! [`PasswordStore`]: crate::auth::account_routes::PasswordStore
//! [`AdminBackend`]: crate::routes::admin_store::AdminBackend
//! [`AdminStore`]: crate::cli::admin::AdminStore

mod accounts;
mod audit_log;
mod entities;
mod identities;
mod meta;
mod migration;
mod rooms;
#[cfg(test)]
mod tests;

pub use entities::{account, audit, identity, room};
use sea_orm::{ConnectOptions, Database, DatabaseConnection};
use sea_orm_migration::MigratorTrait;

use crate::store::Store;

/// Backend error for [`SqlStore`]: one type serves every trait impl so a
/// single store value fits all handler states.
#[derive(Debug)]
pub enum SqlStoreError {
    /// SeaORM/SQLite failure.
    Db(sea_orm::DbErr),
    /// Inner-Valkey failure (throttle, session index, room-state reads).
    Valkey(crate::store::StoreError),
    /// Room record JSON failure (read or write).
    Json(serde_json::Error),
    /// Bad `DATABASE_URL` (non-SQLite scheme until SYNC-165).
    Config(String),
    /// The store was built without Valkey and a Valkey-backed half was
    /// called (unit tests only; the server always wires Valkey).
    Unavailable(&'static str),
}

impl std::fmt::Display for SqlStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Db(err) => write!(f, "sql store: {err}"),
            Self::Valkey(err) => write!(f, "sql store valkey: {err}"),
            Self::Json(err) => write!(f, "sql store json: {err}"),
            Self::Config(detail) => write!(f, "sql store config: {detail}"),
            Self::Unavailable(what) => write!(f, "sql store unavailable: {what}"),
        }
    }
}

impl std::error::Error for SqlStoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Db(err) => Some(err),
            Self::Valkey(err) => Some(err),
            Self::Json(err) => Some(err),
            Self::Config(_) | Self::Unavailable(_) => None,
        }
    }
}

impl From<sea_orm::DbErr> for SqlStoreError {
    fn from(err: sea_orm::DbErr) -> Self {
        Self::Db(err)
    }
}

impl From<crate::store::StoreError> for SqlStoreError {
    fn from(err: crate::store::StoreError) -> Self {
        Self::Valkey(err)
    }
}

impl From<serde_json::Error> for SqlStoreError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

/// SQLite metadata backend: a SeaORM connection plus the Valkey handle
/// for the ephemeral halves (throttle, session index, room state).
#[derive(Clone)]
pub struct SqlStore {
    db: DatabaseConnection,
    valkey: Option<Store>,
}

impl std::fmt::Debug for SqlStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqlStore")
            .field("valkey", &self.valkey.is_some())
            .finish_non_exhaustive()
    }
}

impl SqlStore {
    /// Connect to `database_url`, create the file and parent dirs when
    /// missing, and run the pending migrations. `valkey` serves the
    /// ephemeral halves; the server always passes its live handle.
    pub async fn connect(database_url: &str, valkey: Store) -> Result<Self, SqlStoreError> {
        Ok(Self {
            db: connect_db(database_url).await?,
            valkey: Some(valkey),
        })
    }

    /// Connect without Valkey: the four storage traits work, the
    /// Valkey-backed halves fail with [`SqlStoreError::Unavailable`].
    /// Unit tests (and only they) use this.
    pub async fn connect_sql_only(database_url: &str) -> Result<Self, SqlStoreError> {
        Ok(Self {
            db: connect_db(database_url).await?,
            valkey: None,
        })
    }

    /// The SeaORM connection (migration tests, debugging).
    #[must_use]
    pub fn db(&self) -> &DatabaseConnection {
        &self.db
    }

    /// The inner Valkey handle, or [`SqlStoreError::Unavailable`] when
    /// the store was built with [`connect_sql_only`](Self::connect_sql_only).
    fn valkey(&self) -> Result<&Store, SqlStoreError> {
        self.valkey.as_ref().ok_or(SqlStoreError::Unavailable(
            "valkey-backed half called on a Valkey-less store",
        ))
    }
}

/// `true` when `err` is a unique-constraint violation (a lost claim race:
/// the caller re-reads to tell a taken name from a uid collision).
fn is_unique_violation(err: &sea_orm::DbErr) -> bool {
    err.to_string().contains("UNIQUE constraint failed")
}

/// Open the SQLite database and run [`migration::Migrator`] to the head.
async fn connect_db(database_url: &str) -> Result<DatabaseConnection, SqlStoreError> {
    let url = database_url.trim();
    if !url.starts_with("sqlite:") {
        return Err(SqlStoreError::Config(format!(
            "only sqlite: URLs are supported (Postgres lands in SYNC-165): {url:?}"
        )));
    }
    if let Some(path) = sqlite_file_path(url)
        && let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await.map_err(|err| {
            SqlStoreError::Config(format!("cannot create database dir {parent:?}: {err}"))
        })?;
    }
    let mut opt = ConnectOptions::new(with_create_mode(url));
    opt.sqlx_logging(false).max_connections(8);
    let db = Database::connect(opt).await?;
    migration::Migrator::up(&db, None).await?;
    Ok(db)
}

/// Ensure the sqlite URL creates the file when missing (`?mode=rwc`,
/// appended only when the URL sets no `mode` itself).
fn with_create_mode(url: &str) -> String {
    if url.contains("mode=") {
        return url.to_owned();
    }
    if url.contains('?') {
        format!("{url}&mode=rwc")
    } else {
        format!("{url}?mode=rwc")
    }
}

/// File path carried by a `sqlite:` URL, or `None` for `:memory:`.
fn sqlite_file_path(url: &str) -> Option<std::path::PathBuf> {
    let rest = url.strip_prefix("sqlite:")?;
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let path = rest.split(['?', '#']).next().unwrap_or("");
    if path.is_empty() || path == ":memory:" {
        return None;
    }
    Some(std::path::PathBuf::from(path))
}
