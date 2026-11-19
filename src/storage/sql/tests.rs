//! SQL contract test: the shared suite on a fresh SQLite file (SYNC-163).
//!
//! Each run gets its own temp-dir database (no Valkey needed: the suite
//! only exercises the SQL-backed halves), then
//! [`run_storage_contract`](crate::storage::contract::run_storage_contract)
//! proves the same behaviour as the Valkey backend.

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
