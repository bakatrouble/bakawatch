//! SQL contract tests: the shared suite on a fresh SQLite file (SYNC-163)
//! and on a scratch Postgres database (SYNC-165).
//!
//! Each SQLite run gets its own temp-dir database; each Postgres run gets
//! its own scratch database inside the server named by
//! `BAKASYNC_TEST_POSTGRES_URL` (e.g.
//! `postgres://user:pass@127.0.0.1:5432/bakasync_test`), created before
//! the run and dropped after, so runs never see each other's data. No
//! Valkey is needed: the suite only exercises the SQL-backed halves.
//! [`run_storage_contract`](crate::storage::contract::run_storage_contract)
//! then proves the same behaviour as the Valkey backend.
//!
//! Without `BAKASYNC_TEST_POSTGRES_URL` the Postgres test prints SKIP and
//! passes; nothing about Postgres is asserted in that case.

use super::SqlStore;
use crate::storage::contract::run_storage_contract;

#[tokio::test]
async fn storage_contract_holds_for_sql_backend() {
    let dir = tempfile::tempdir().expect("tempdir");
    let url = format!(
        "sqlite://{}?mode=rwc",
        dir.path().join("contract.db").display()
    );
    let store = SqlStore::connect_sql_only(&url)
        .await
        .expect("sqlite connect plus migrations");
    run_storage_contract(&store)
        .await
        .expect("storage contract");
}

/// Postgres flavour of the shared suite (SYNC-165): a scratch database
/// per run, dropped afterwards. Needs a reachable server; set
/// `BAKASYNC_TEST_POSTGRES_URL` to e.g.
/// `postgres://user:pass@127.0.0.1:5432/bakasync_test`.
#[tokio::test]
async fn storage_contract_holds_for_postgres_backend() {
    let base_url = match std::env::var("BAKASYNC_TEST_POSTGRES_URL")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
    {
        Some(url) => url,
        None => {
            println!(
                "SKIP postgres contract: BAKASYNC_TEST_POSTGRES_URL is unset; set it to e.g. \
                 postgres://user:pass@127.0.0.1:5432/bakasync_test to run"
            );
            return;
        }
    };
    let scratch = format!(
        "bakasync_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    );
    let scratch_url = with_db_name(&base_url, &scratch);
    create_database(&base_url, &scratch)
        .await
        .expect("create scratch postgres database");
    let outcome = run_postgres_contract(&scratch_url).await;
    drop_database(&base_url, &scratch).await;
    outcome.expect("storage contract");
}

async fn run_postgres_contract(url: &str) -> Result<(), String> {
    let store = SqlStore::connect_sql_only(url)
        .await
        .map_err(|e| format!("postgres connect plus migrations: {e:?}"))?;
    run_storage_contract(&store).await
}

/// `base` with its database path replaced by `db` (the scratch name, or
/// the `postgres` maintenance database for admin statements).
fn with_db_name(base: &str, db: &str) -> String {
    let mut url = url::Url::parse(base).expect("postgres test URL parses");
    url.set_path(db);
    url.to_string()
}

/// `CREATE` the scratch database through the maintenance database; the
/// test itself connects to the scratch one afterwards. The generated
/// name is `[a-z0-9_]` only, so quoting is just belt and braces.
async fn create_database(base_url: &str, db: &str) -> Result<(), sea_orm::DbErr> {
    use sea_orm::ConnectionTrait;
    let admin_url = with_db_name(base_url, "postgres");
    let admin = sea_orm::Database::connect(admin_url).await?;
    admin
        .execute_unprepared(&format!(r#"CREATE DATABASE "{db}""#))
        .await?;
    admin.close().await?;
    Ok(())
}

/// Best-effort cleanup: the store's pool is dropped before this runs, and
/// `WITH (FORCE)` drops any stragglers. A failure only warns — the next
/// run uses a fresh unique name either way.
async fn drop_database(base_url: &str, db: &str) {
    use sea_orm::ConnectionTrait;
    let admin_url = with_db_name(base_url, "postgres");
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
