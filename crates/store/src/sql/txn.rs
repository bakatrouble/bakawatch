//! Transactions for the SQL backend.
//!
//! A write transaction that reads before it writes starts with `BEGIN
//! IMMEDIATE` on SQLite: the write lock is taken at `BEGIN`, so a concurrent
//! writer waits instead of failing a lock upgrade. Postgres keeps the plain
//! `BEGIN`: its row locks serialize the same writers.

use sea_orm::{
    DatabaseTransaction, DbBackend, DbErr, SqliteTransactionMode, TransactionOptions,
    TransactionTrait,
};

use super::SqlStore;

impl SqlStore {
    /// Open a write transaction (see the module note for the SQLite mode).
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
