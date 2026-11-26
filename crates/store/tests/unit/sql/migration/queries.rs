//! SQL helpers for the migration checks.

use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, QueryResult, Statement};

pub(super) async fn query_one(
    db: &DatabaseConnection,
    backend: DbBackend,
    sql: &str,
) -> QueryResult {
    db.query_one_raw(Statement::from_string(backend, sql))
        .await
        .expect("query")
        .expect("row")
}

pub(super) async fn query_all(
    db: &DatabaseConnection,
    backend: DbBackend,
    sql: &str,
) -> Vec<QueryResult> {
    db.query_all_raw(Statement::from_string(backend, sql))
        .await
        .expect("query")
}

pub(super) async fn count(db: &DatabaseConnection, backend: DbBackend, sql: &str) -> i64 {
    query_one(db, backend, sql)
        .await
        .try_get("", "n")
        .expect("count")
}
