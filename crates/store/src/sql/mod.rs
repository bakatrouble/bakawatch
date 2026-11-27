//! SQLite and Postgres metadata backend over SeaORM.
//!
//! [`SqlStore`] holds the durable operations (accounts, identities, the
//! room registry, the audit log) as crate-private inherent methods. The
//! public surface is the repo structs in [`crate::store`], which forward to
//! it. The ephemeral halves — login throttle, the session index and records,
//! the room record's live half, previews, media — stay in Valkey through the
//! inner [`Store`], exactly like the rest of the server.
//!
//! The server builds one [`SqlStore`] in `run_serve` (and one in
//! `run_admin_create`) and passes it to every metadata state; the choice
//! of SQL over Valkey lives in that one construction site. Per-entity SQL
//! helpers (the room loader, the row conversions, the room writer) live in
//! [`helpers`]; the behaviour suite every backend runs lives in `contract`.
//!

#[cfg(any(test, feature = "test-helpers"))]
pub mod contract;
pub mod entities;
pub(crate) mod helpers;
mod migration;

pub use entities::{account, audit, identity, room};
use sea_orm::{
    ConnectOptions, Database, DatabaseConnection, DatabaseTransaction, DbBackend, DbErr,
    SqliteTransactionMode, TransactionOptions, TransactionTrait,
};
use sea_orm_migration::MigratorTrait;

use crate::valkey::Store;

/// Backend error for [`SqlStore`]: one type serves every repo operation so a
/// single store value fits all handler states.
#[derive(Debug)]
pub enum SqlStoreError {
    /// SeaORM/SQLite failure.
    Db(sea_orm::DbErr),
    /// Inner-Valkey failure (throttle, session index, room-state reads).
    Valkey(crate::valkey::StoreError),
    /// Room record JSON failure (read or write).
    Json(serde_json::Error),
    /// A stored row that does not decode to its domain value (a bad enum
    /// text, a negative count). Never written by this code; reported, not
    /// repaired.
    Corrupt(String),
    /// Bad `DATABASE_URL` (anything but a `sqlite:` or `postgres://` URL).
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
            Self::Corrupt(detail) => write!(f, "sql store corrupt row: {detail}"),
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
            Self::Config(_) | Self::Corrupt(_) | Self::Unavailable(_) => None,
        }
    }
}

impl From<sea_orm::DbErr> for SqlStoreError {
    fn from(err: sea_orm::DbErr) -> Self {
        Self::Db(err)
    }
}

impl From<crate::valkey::StoreError> for SqlStoreError {
    fn from(err: crate::valkey::StoreError) -> Self {
        Self::Valkey(err)
    }
}

impl From<crate::room_state::RoomStoreError> for SqlStoreError {
    fn from(err: crate::room_state::RoomStoreError) -> Self {
        match err {
            crate::room_state::RoomStoreError::Store(err) => Self::Valkey(err),
            crate::room_state::RoomStoreError::Json(err) => Self::Json(err),
        }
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
    /// Connect to `database_url` (`sqlite:` creates the file and parent
    /// dirs when missing; `postgres://` connects to the existing
    /// database) and run the pending migrations. `valkey` serves the
    /// ephemeral halves; the server always passes its live handle.
    pub async fn connect(database_url: &str, valkey: Store) -> Result<Self, SqlStoreError> {
        Ok(Self {
            db: connect_db(database_url).await?,
            valkey: Some(valkey),
        })
    }

    /// Connect without Valkey: the four storage repos work, the
    /// Valkey-backed halves fail with [`SqlStoreError::Unavailable`].
    /// Unit tests (and only they) use this.
    #[cfg(any(test, feature = "test-helpers"))]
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

    /// Open a write transaction for a SQL operation that spans statements.
    ///
    /// A transaction that reads before it writes starts with `BEGIN
    /// IMMEDIATE` on SQLite: the write lock is taken at `BEGIN`, so a
    /// concurrent writer waits instead of failing a lock upgrade. Postgres
    /// keeps the plain `BEGIN`: its row locks serialize the same writers.
    pub(crate) async fn begin_write(&self) -> Result<DatabaseTransaction, DbErr> {
        if self.db.get_database_backend() == DbBackend::Sqlite {
            self.db
                .begin_with_options(TransactionOptions {
                    sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
                    ..TransactionOptions::default()
                })
                .await
        } else {
            self.db.begin().await
        }
    }
}

/// `true` when `err` is a unique-constraint violation (a lost claim race:
/// the caller re-reads to tell a taken name from a uid collision).
/// SQLite reports `UNIQUE constraint failed`; Postgres reports
/// `duplicate key value violates unique constraint`.
pub(crate) fn is_unique_violation(err: &sea_orm::DbErr) -> bool {
    let msg = err.to_string();
    msg.contains("UNIQUE constraint failed") || msg.contains("duplicate key")
}

/// Open the SQL database picked by the URL scheme (`sqlite:` or
/// `postgres://`) and run [`migration::Migrator`] to the
/// head. The same entity and repository code serves both backends; the
/// migration uses only SeaORM builder types that map cleanly to both
/// (text/boolean/big-integer columns, a unique index on `username_lower`
/// for the case-insensitive claim, an autoincrement big-integer audit
/// key), so the one migration set applies unchanged on Postgres.
async fn connect_db(database_url: &str) -> Result<DatabaseConnection, SqlStoreError> {
    let url = database_url.trim();
    if url.starts_with("sqlite:") {
        return connect_sqlite(url).await;
    }
    if url.starts_with("postgres://") {
        return connect_postgres(url).await;
    }
    Err(SqlStoreError::Config(format!(
        "only sqlite: and postgres:// URLs are supported: {url:?}"
    )))
}

/// SQLite path: create the file and parent dirs when missing, then
/// migrate.
#[allow(
    clippy::unnecessary_debug_formatting,
    reason = "std::path::Path has no Display; Debug is required here."
)]
async fn connect_sqlite(url: &str) -> Result<DatabaseConnection, SqlStoreError> {
    if let Some(path) = sqlite_file_path(url)
        && let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await.map_err(|err| {
            SqlStoreError::Config(format!("cannot create database dir {parent:?}: {err}"))
        })?;
    }
    // Migrations run on their own single connection: they run DDL (drop and
    // recreate tables and indexes), and spread over a pool a connection can
    // work from a stale schema and fail with "index already exists" (seen
    // under parallel test load). The runtime pool opens only after the schema
    // is final, so reads keep their connections.
    let mut migrate_opt = ConnectOptions::new(with_create_mode(url));
    migrate_opt.sqlx_logging(false).max_connections(1);
    let migrate_db = Database::connect(migrate_opt).await?;
    migration::Migrator::up(&migrate_db, None).await?;
    // An in-memory database lives only as long as one connection is open:
    // closing the migration connection would drop the schema. Keep that
    // single connection as the whole pool (test databases only).
    if url.contains("mode=memory") {
        return Ok(migrate_db);
    }
    migrate_db.close().await?;
    let mut opt = ConnectOptions::new(with_create_mode(url));
    opt.sqlx_logging(false).max_connections(8);
    Ok(Database::connect(opt).await?)
}

/// Postgres path: the database must already exist (created by
/// whoever provisions the server, or by the contract test per run); the
/// migrator brings an empty one to the head, and re-runs are no-ops via
/// the `seaql_migrations` table, exactly like SQLite.
async fn connect_postgres(url: &str) -> Result<DatabaseConnection, SqlStoreError> {
    let mut opt = ConnectOptions::new(url.to_owned());
    opt.sqlx_logging(false).max_connections(8);
    let db = Database::connect(opt).await?;
    migration::Migrator::up(&db, None).await?;
    Ok(db)
}

/// Open `url` and apply migrations up to `steps` (every pending one when
/// `None`), returning the connection. Tests seed a database at an earlier
/// schema with `Some(n)`, then finish the migrations with `None`.
///
/// # Errors
///
/// A connection or migration failure.
#[cfg(any(test, feature = "test-helpers"))]
pub async fn migrate_steps(
    url: &str,
    steps: Option<u32>,
) -> Result<DatabaseConnection, SqlStoreError> {
    let target = if url.starts_with("sqlite:") {
        with_create_mode(url)
    } else {
        url.to_owned()
    };
    let mut opt = ConnectOptions::new(target);
    opt.sqlx_logging(false).max_connections(1);
    let db = sea_orm::Database::connect(opt).await?;
    migration::Migrator::up(&db, steps).await?;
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
