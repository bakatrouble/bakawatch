//! Test environment helpers.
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
//! Integration tests run against a live Valkey at `VALKEY_TEST_URL` (the
//! `mise run test` runs `scripts/test-suite.py`, which starts a local kevy for
//! it). Use
//! [`live_valkey`] to get a store with an empty keyspace and a lock that
//! serializes tests on that database. SQL helpers build on
//! [`SqlStore`](crate::sql::SqlStore): in-memory SQLite per test
//! ([`live_sql`]) and scratch Postgres databases (created before the run,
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

/// Connect to the live Valkey named by [`valkey_test_url`] on a fresh
/// keyspace (a unique key prefix), with the default per-operation bound.
pub async fn connect_test_store() -> Result<Store, crate::valkey::StoreError> {
    Ok(connect_store(&valkey_test_url())
        .await?
        .with_key_prefix(&unique_prefix()))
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

/// Create the scratch Postgres database `db` on the server at `base_url` and
/// return its URL. The caller migrates it (see [`crate::sql::migrate_steps`])
/// and drops it with [`drop_postgres_scratch`].
///
/// # Errors
///
/// The database cannot be created (missing rights, or it already exists).
pub async fn postgres_scratch_url(base_url: &str, db: &str) -> Result<String, sea_orm::DbErr> {
    create_postgres_database(base_url, db).await?;
    Ok(with_postgres_db_name(base_url, db))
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

/// Connect a SQL-only [`SqlStore`] to `url` (migrations run on connect;
/// no Valkey handle needed).
pub async fn connect_sql_only(url: &str) -> Result<SqlStore, crate::sql::SqlStoreError> {
    SqlStore::connect_sql_only(url).await
}

/// Postgres base URL for scratch-database tests, from
/// `BAKAWATCH_TEST_POSTGRES_URL` (e.g.
/// `postgres://user:pass@127.0.0.1:5432/bakawatch_test`), or `None` when
/// unset (the test prints SKIP and passes, as in `sql::tests`).
#[must_use]
pub fn postgres_test_base_url() -> Option<String> {
    std::env::var("BAKAWATCH_TEST_POSTGRES_URL").ok()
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

/// Raw Valkey commands for test assertions and fixtures (`EXISTS`,
/// `SADD`, `SMEMBERS`, ...). Production code never uses these: it goes
/// through the typed store API.
#[derive(Clone)]
pub struct Kv {
    conn: redis::aio::ConnectionManager,
    prefix: String,
}

impl Kv {
    async fn run<T: redis::FromRedisValue>(&self, cmd: &mut redis::Cmd) -> T {
        let mut conn = self.conn.clone();
        cmd.query_async(&mut conn)
            .await
            .expect("raw Valkey command")
    }

    /// The key as the store sees it (the test's prefix applied).
    fn p(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    /// `EXISTS key`.
    pub async fn has_key(&self, key: &str) -> bool {
        self.run::<i64>(redis::cmd("EXISTS").arg(self.p(key))).await == 1
    }

    /// `SET key value`.
    pub async fn set(&self, key: &str, value: &str) {
        self.run::<()>(redis::cmd("SET").arg(self.p(key)).arg(value))
            .await;
    }

    /// `SET key value EX ttl`.
    pub async fn set_ex(&self, key: &str, value: &str, ttl_secs: u64) {
        self.run::<()>(
            redis::cmd("SET")
                .arg(self.p(key))
                .arg(value)
                .arg("EX")
                .arg(ttl_secs),
        )
        .await;
    }

    /// `GET key`.
    pub async fn get(&self, key: &str) -> Option<String> {
        self.run(redis::cmd("GET").arg(self.p(key))).await
    }

    /// `DEL key`.
    pub async fn del(&self, key: &str) {
        self.run::<i64>(redis::cmd("DEL").arg(self.p(key))).await;
    }

    /// `HSET key field value`.
    pub async fn hset(&self, key: &str, field: &str, value: &str) {
        self.run::<i64>(redis::cmd("HSET").arg(self.p(key)).arg(field).arg(value))
            .await;
    }

    /// `HGET key field`.
    pub async fn hget(&self, key: &str, field: &str) -> Option<String> {
        self.run(redis::cmd("HGET").arg(self.p(key)).arg(field))
            .await
    }

    /// `SADD key member`.
    pub async fn sadd(&self, key: &str, member: &str) {
        self.run::<i64>(redis::cmd("SADD").arg(self.p(key)).arg(member))
            .await;
    }

    /// `SMEMBERS key`, sorted.
    pub async fn set_members(&self, key: &str) -> Vec<String> {
        let mut members: Vec<String> = self.run(redis::cmd("SMEMBERS").arg(self.p(key))).await;
        members.sort();
        members
    }

    /// `LRANGE key 0 -1`.
    pub async fn list(&self, key: &str) -> Vec<String> {
        self.run(redis::cmd("LRANGE").arg(self.p(key)).arg(0).arg(-1))
            .await
    }

    /// `TTL key`; `None` when the key is missing or has no expiry.
    pub async fn ttl(&self, key: &str) -> Option<i64> {
        let n: i64 = self.run(redis::cmd("TTL").arg(self.p(key))).await;
        (n >= 0).then_some(n)
    }

    /// `EXPIRE key ttl`.
    pub async fn expire(&self, key: &str, ttl_secs: u64) {
        self.run::<i64>(redis::cmd("EXPIRE").arg(self.p(key)).arg(ttl_secs))
            .await;
    }
}

/// A live Valkey store on its own keyspace (a unique prefix), with raw
/// commands for assertions and fixtures.
pub struct LiveValkey {
    /// The store the test drives.
    pub store: Store,
    /// Raw commands on the same keyspace.
    pub kv: Kv,
}

/// A unique key prefix for one test: tests on the same server never see each
/// other's keys.
fn unique_prefix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("t:{}:{nanos:x}:{n}:", std::process::id())
}

/// Connect to `VALKEY_TEST_URL` on a fresh keyspace (see [`unique_prefix`]).
///
/// # Panics
///
/// Panics when `VALKEY_TEST_URL` is unset or the server is unreachable.
pub async fn live_valkey() -> LiveValkey {
    let url = valkey_test_url();
    let prefix = unique_prefix();
    let store = connect_store(&url)
        .await
        .expect("connect to VALKEY_TEST_URL")
        .with_key_prefix(&prefix);
    let conn = redis::Client::open(url.as_str())
        .expect("VALKEY_TEST_URL parses")
        .get_connection_manager()
        .await
        .expect("connect raw test connection");
    LiveValkey {
        store,
        kv: Kv { conn, prefix },
    }
}

/// The full repo handle on a fresh live Valkey keyspace and an in-memory SQL
/// database: what the realtime and ws tests run against instead of fakes.
///
/// # Panics
///
/// Panics when `VALKEY_TEST_URL` is unset or a backend is unreachable.
pub async fn live_store() -> crate::Store {
    let valkey = live_valkey().await;
    let sql = valkey.store.live_sql().await;
    crate::Store::from_parts(valkey.store, sql)
}

impl Store {
    /// A SQL metadata store on a fresh in-memory SQLite database, paired with the
    /// live Valkey `valkey`. Each call gets its own database (shared-cache name),
    /// so tests never see each other's rows.
    ///
    /// # Panics
    ///
    /// Panics when the database cannot be opened or migrated.
    pub async fn live_sql(&self) -> SqlStore {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let url = format!(
            "sqlite:file:bakawatch-test-{}-{n}?mode=memory&cache=shared",
            std::process::id()
        );
        SqlStore::connect(&url, self.clone())
            .await
            .expect("connect in-memory SQLite")
    }
}

impl crate::Store {
    /// Make the room's identity write fail for real: a plain string at
    /// `room:{room_id}:identity` turns the identity HASH write into a Valkey
    /// `WRONGTYPE` error, with no fake in the path.
    ///
    /// # Errors
    ///
    /// A Valkey failure while planting the key.
    pub async fn plant_identity_wrong_type(
        &self,
        room_id: &str,
    ) -> Result<(), crate::valkey::StoreError> {
        self.live
            .cache
            .set(&crate::valkey::keys::room_identity(room_id), "not-a-hash")
            .await
    }
}
