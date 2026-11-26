//! Transactions for the SQL backend.
//!
//! A write transaction that reads before it writes starts with `BEGIN
//! IMMEDIATE` on SQLite: the write lock is taken at `BEGIN`, so a concurrent
//! writer waits instead of failing a lock upgrade. Postgres keeps the plain
//! `BEGIN`: its row locks serialize the same writers.

use sea_orm::{
    DatabaseConnection, DatabaseTransaction, DbBackend, DbErr, SqliteTransactionMode,
    TransactionOptions, TransactionTrait,
};

/// Open a write transaction on `db` (see the module note for the SQLite mode).
pub(crate) async fn begin_write(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    if db.get_database_backend() == DbBackend::Sqlite {
        db.begin_with_options(TransactionOptions {
            sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
            ..TransactionOptions::default()
        })
        .await
    } else {
        db.begin().await
    }
}
