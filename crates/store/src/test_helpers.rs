//! Test environment helpers (SYNC-217).
//!
//! When tests need a Valkey or SQL environment, they call these helpers;
//! they never build the setup themselves (no direct `redis::`, `sea_orm::`
//! or `sqlx::` items, no `VALKEY_TEST_URL` plumbing scattered across
//! crates). Production code never uses this module: it only reads
//! environment variables and connects stores for tests.
//!
//! Test-only by convention (like `#[cfg(test)]` code): panics carry the
//! operator hint, so `expect` is allowed in this module.
//!
//! The helpers work with both backends used in this workspace:
//! * live Valkey at `VALKEY_TEST_URL` (skipped when unset, like before),
//! * the in-process `kevy` server through `tests/support` (root crate).
//!
//! SQL helpers build on [`SqlStore`](crate::sql::SqlStore): fresh SQLite
//! files per test and scratch Postgres databases (created before the run,
//! dropped after, mirroring `sql::tests`).

use std::path::Path;
use std::time::Duration;

use crate::sql::SqlStore;
use crate::valkey::{DEFAULT_OP_TIMEOUT_MS, Store};

/// Valkey URL for tests, from `VALKEY_TEST_URL` (e.g.
/// `redis://127.0.0.1:6399`). Panics with a hint when unset; live-Valkey
/// tests call this instead of reading the environment themselves.
#[must_use]
pub fn valkey_test_url() -> String {
    std::env::var("VALKEY_TEST_URL")
        .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)")
}

/// Connect to the Valkey at `url` with the default per-operation bound.
pub async fn connect_store(url: &str) -> Result<Store, crate::valkey::StoreError> {
    Store::connect(url).await
}

/// Connect to the Valkey at `url` with an explicit per-operation bound.
pub async fn connect_store_with_timeout(
    url: &str,
    op_timeout: Duration,
) -> Result<Store, crate::valkey::StoreError> {
    Store::connect_with_timeout(url, op_timeout).await
}

/// Connect to the live Valkey named by [`valkey_test_url`] with the default
/// per-operation bound.
pub async fn connect_test_store() -> Result<Store, crate::valkey::StoreError> {
    connect_store(&valkey_test_url()).await
}

/// Connect to the live Valkey named by [`valkey_test_url`] with an
/// explicit per-operation bound (tight-SLO tests).
pub async fn connect_test_store_with_timeout(
    op_timeout: Duration,
) -> Result<Store, crate::valkey::StoreError> {
    connect_store_with_timeout(&valkey_test_url(), op_timeout).await
}

/// Default per-operation bound for live-Valkey tests, in milliseconds.
#[must_use]
pub fn default_test_op_timeout_ms() -> u64 {
    DEFAULT_OP_TIMEOUT_MS
}

/// `base` with its database path replaced by `db` (the scratch name, or
/// the `postgres` maintenance database for admin statements).
fn with_postgres_db_name(base: &str, db: &str) -> String {
    let mut url = url::Url::parse(base).expect("postgres test URL parses");
    url.set_path(db);
    url.to_string()
}

/// `CREATE` the scratch database through the maintenance database; the
/// caller connects to the scratch one afterwards.
async fn create_postgres_database(base_url: &str, db: &str) -> Result<(), sea_orm::DbErr> {
    use sea_orm::ConnectionTrait;
    let admin = sea_orm::Database::connect(with_postgres_db_name(base_url, "postgres")).await?;
    admin
        .execute_unprepared(&format!(r#"CREATE DATABASE "{db}""#))
        .await?;
    admin.close().await?;
    Ok(())
}

/// Best-effort cleanup: the store's pool is dropped before this runs, and
/// `WITH (FORCE)` drops any stragglers. A failure only warns — the next
/// run uses a fresh unique name either way.
pub async fn drop_postgres_scratch(base_url: &str, db: &str) {
    use sea_orm::ConnectionTrait;
    let admin_url = with_postgres_db_name(base_url, "postgres");
    let Ok(admin) = sea_orm::Database::connect(admin_url).await else {
        return;
    };
    if let Err(err) = admin
        .execute_unprepared(&format!(r#"DROP DATABASE IF EXISTS "{db}" WITH (FORCE)"#))
        .await
    {
        eprintln!("postgres test cleanup: cannot drop {db}: {err}");
    }
    let _ = admin.close().await;
}
/// Unique key suffix for one test (`{prefix}-{pid}-{nanos}-{counter}`),
/// so parallel tests never share rooms or users.
pub fn unique_test_key(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("{prefix}-{}-{nanos:x}-{n:04x}", std::process::id() % 1000)
}

/// SQLite URL for a scratch database file (created by migrations on
/// connect, `mode=rwc`).
#[must_use]
pub fn sqlite_test_url(db_file: &Path) -> String {
    format!("sqlite://{}?mode=rwc", db_file.display())
}

/// Connect a fresh SQL-only [`SqlStore`] to a scratch SQLite file
/// (migrations run on connect). The caller owns the temp directory;
/// dropping it removes the database.
pub async fn connect_sqlite_test(db_file: &Path) -> Result<SqlStore, crate::sql::SqlStoreError> {
    connect_sql_only(&sqlite_test_url(db_file)).await
}

/// Connect a SQL [`SqlStore`] to `url` on top of the given Valkey handle
/// (production shape: SQL metadata plus live Valkey).
pub async fn connect_sql(url: &str, valkey: Store) -> Result<SqlStore, crate::sql::SqlStoreError> {
    SqlStore::connect(url, valkey).await
}

/// Connect a SQL-only [`SqlStore`] to `url` (migrations run on connect;
/// no Valkey handle needed).
pub async fn connect_sql_only(url: &str) -> Result<SqlStore, crate::sql::SqlStoreError> {
    SqlStore::connect_sql_only(url).await
}

/// Postgres base URL for scratch-database tests, from
/// `BAKASYNC_TEST_POSTGRES_URL` (e.g.
/// `postgres://user:pass@127.0.0.1:5432/bakasync_test`), or `None` when
/// unset (the test prints SKIP and passes, as in `sql::tests`).
#[must_use]
pub fn postgres_test_base_url() -> Option<String> {
    std::env::var("BAKASYNC_TEST_POSTGRES_URL").ok()
}

/// Create a scratch Postgres database `db` on the admin connection and run
/// migrations, returning a SQL-only [`SqlStore`] on it. The generated name
/// must be `[a-z0-9_]` (quoting is belt and braces); the caller drops the
/// database with [`drop_postgres_scratch`] after the run so parallel runs
/// never see each other's data.
pub async fn connect_postgres_scratch(
    base_url: &str,
    db: &str,
) -> Result<SqlStore, crate::sql::SqlStoreError> {
    create_postgres_database(base_url, db).await?;
    SqlStore::connect_sql_only(&with_postgres_db_name(base_url, db)).await
}
