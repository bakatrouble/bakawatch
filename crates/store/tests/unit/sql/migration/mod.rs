//! The room-columns migration on a database that holds rooms written before
//! it. The database is seeded at the schema the migration starts from, the
//! rest of the migrations run, and every converted field is checked in SQL
//! and through the merged read the server uses. The same checks run on
//! SQLite (always) and on a scratch Postgres database when
//! `BAKAWATCH_TEST_POSTGRES_URL` is set (SKIP otherwise).

use bakawatch_store::test_helpers::{postgres_test_base_url, sqlite_test_url};
use sea_orm::DbBackend;

use audit::{check_audits, seed_audits};
use fixtures::seed;
use merged_read::check_merged_read;
use rooms::{
    check_children, check_instance_ids, check_item_source_kinds, check_owner_roles,
    check_room_columns,
};
use schema::check_schema_and_identities;
use timestamps::{check_empty_index, check_timestamp_columns};

mod audit;
mod fixtures;
mod merged_read;
mod queries;
mod rooms;
mod schema;
mod timestamps;

/// The pre-migration schema (two migrations) with its rows seeded, then the
/// migrations run to the head on the same database.
async fn migrate_from_seeded(url: &str) {
    let before = bakawatch_store::sql::migrate_steps(url, Some(2))
        .await
        .expect("pre-room-columns schema");
    seed(&before).await;
    drop(before);
    // The schema before the typed-columns migration: the audit JSON is still
    // `audits.entry`.
    // `steps` counts pending migrations: one more is the room-columns step.
    let mid = bakawatch_store::sql::migrate_steps(url, Some(1))
        .await
        .expect("pre-typed-columns schema");
    seed_audits(&mid).await;
    drop(mid);
    bakawatch_store::sql::migrate_steps(url, None)
        .await
        .expect("migration to head");
}

/// Every schema and row check of the migration, on `url`'s backend.
async fn check_migrated(url: &str, backend: DbBackend) {
    let db = bakawatch_store::sql::migrate_steps(url, None)
        .await
        .expect("open");
    check_room_columns(&db, backend).await;
    check_owner_roles(&db, backend).await;
    check_instance_ids(&db, backend).await;
    check_children(&db, backend).await;
    check_item_source_kinds(&db, backend).await;
    check_schema_and_identities(&db, backend).await;
    check_timestamp_columns(&db, backend).await;
    check_empty_index(&db, backend).await;
    check_audits(&db, backend).await;
    check_merged_read(url).await;
}

#[tokio::test]
async fn sqlite_migration_converts_every_room_and_drops_state_json() {
    let dir = tempfile::tempdir().expect("tempdir");
    let url = sqlite_test_url(&dir.path().join("migrate.db"));
    migrate_from_seeded(&url).await;
    check_migrated(&url, DbBackend::Sqlite).await;
}

#[tokio::test]
async fn postgres_migration_converts_every_room_and_drops_state_json() {
    let Some(base) = postgres_test_base_url() else {
        eprintln!("SKIP: BAKAWATCH_TEST_POSTGRES_URL unset");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!("bw_migrate_{}_{nanos:x}", std::process::id());
    let url = bakawatch_store::test_helpers::postgres_scratch_url(&base, &name)
        .await
        .expect("scratch database");
    migrate_from_seeded(&url).await;
    check_migrated(&url, DbBackend::Postgres).await;
    bakawatch_store::test_helpers::drop_postgres_scratch(&base, &name).await;
}
