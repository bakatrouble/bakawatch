//! Checks on the converted timestamp columns: the stored form, the column
//! type on each backend, and the empty-mark index that the sweep uses.

use super::queries::{query_all, query_one};
use bakawatch_store::sql::entities::{account, identity};
use sea_orm::{DatabaseConnection, DbBackend, EntityTrait};
use time::OffsetDateTime;

/// The stored form of the seeded instants, and the column types the
/// migration left: `timestamp with time zone` on Postgres, RFC 3339 text on
/// SQLite (its declared type is the sea-query `timestamp_with_timezone_text`).
pub(super) async fn check_timestamp_columns(db: &DatabaseConnection, backend: DbBackend) {
    match backend {
        DbBackend::Postgres => {
            for (table, column) in [
                ("rooms", "created_at"),
                ("rooms", "updated_at"),
                ("rooms", "empty_since_ms"),
                ("rooms", "owner_updated_at"),
                ("rooms", "join_password_updated_at"),
                ("accounts", "created_at"),
                ("identities", "created_at"),
            ] {
                let kind: String = query_one(
                    db,
                    backend,
                    &format!(
                        "SELECT data_type AS kind FROM information_schema.columns \
                         WHERE table_name = '{table}' AND column_name = '{column}'"
                    ),
                )
                .await
                .try_get("", "kind")
                .expect("data_type");
                assert_eq!(kind, "timestamp with time zone", "{table}.{column}");
            }
            let stored: String = query_one(
                db,
                backend,
                "SELECT to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS') AS s \
                 FROM accounts WHERE uid = 'u-owner'",
            )
            .await
            .try_get("", "s")
            .expect("text form");
            assert_eq!(stored, "2023-11-14T22:13:20");
        }
        DbBackend::Sqlite => {
            let kind: String = query_one(
                db,
                backend,
                "SELECT typeof(created_at) AS kind FROM rooms WHERE slug = 'lounge'",
            )
            .await
            .try_get("", "kind")
            .expect("typeof");
            assert_eq!(kind, "text", "SQLite stores the instant as text");
            let text: String = query_one(
                db,
                backend,
                "SELECT created_at AS text FROM rooms WHERE slug = 'lounge'",
            )
            .await
            .try_get("", "text")
            .expect("text");
            assert_eq!(text, "2023-11-14T22:13:20Z", "RFC 3339, UTC");
        }
        _ => {}
    }
    // Both backends: the entities read the converted values back.
    let account = account::Entity::find_by_id("u-owner".to_owned())
        .one(db)
        .await
        .expect("account read")
        .expect("u-owner");
    assert_eq!(
        account.created_at,
        OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("in range")
    );
    let link = identity::Entity::find_by_id(("oidc".to_owned(), "sub-1".to_owned()))
        .one(db)
        .await
        .expect("identity read")
        .expect("sub-1");
    assert_eq!(
        link.created_at.unix_timestamp(),
        1_700_000_010,
        "identity link time"
    );
}

/// The empty-mark index is recreated on the converted column, so the sweep's
/// filter and range keep an index on both backends.
pub(super) async fn check_empty_index(db: &DatabaseConnection, backend: DbBackend) {
    match backend {
        DbBackend::Sqlite => {
            let columns = query_all(
                db,
                backend,
                "SELECT name FROM pragma_index_info('idx_rooms_empty_since')",
            )
            .await;
            let names: Vec<String> = columns
                .iter()
                .map(|row| row.try_get("", "name").expect("name"))
                .collect();
            assert_eq!(names, ["empty_since_ms"], "index on the converted column");
        }
        DbBackend::Postgres => {
            let defs = query_all(
                db,
                backend,
                "SELECT indexdef AS def FROM pg_indexes WHERE indexname = 'idx_rooms_empty_since'",
            )
            .await;
            assert_eq!(defs.len(), 1, "index exists");
            let def: String = defs[0].try_get("", "def").expect("def");
            assert!(def.contains("(empty_since_ms)"), "{def}");
        }
        _ => {}
    }
}
