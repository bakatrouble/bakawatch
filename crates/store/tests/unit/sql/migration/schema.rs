//! Checks on the final schema and the rebuilt identities.

use super::queries::{count, query_all, query_one};
use sea_orm::{DatabaseConnection, DbBackend};

/// The dropped column, the identity rebuild, and (on SQLite, where the
/// pragma is per connection) the enforced foreign keys.
pub(super) async fn check_schema_and_identities(db: &DatabaseConnection, backend: DbBackend) {
    if backend == DbBackend::Sqlite {
        let columns = query_all(db, backend, "PRAGMA table_info(rooms)").await;
        let names: Vec<String> = columns
            .iter()
            .map(|row| row.try_get("", "name").expect("name"))
            .collect();
        assert!(
            !names.iter().any(|name| name == "state_json"),
            "state_json still present: {names:?}"
        );
        let fk_violations = query_all(db, backend, "PRAGMA foreign_key_check").await;
        assert!(
            fk_violations.is_empty(),
            "foreign key violations after migration"
        );
        let fk_on = query_one(db, backend, "PRAGMA foreign_keys")
            .await
            .try_get::<i64>("", "foreign_keys")
            .expect("pragma");
        assert_eq!(fk_on, 1, "foreign keys enforced on the migrated connection");
    } else {
        let left: i64 = count(
            db,
            backend,
            "SELECT COUNT(*) AS n FROM information_schema.columns WHERE table_name = 'rooms' AND column_name = 'state_json'",
        )
        .await;
        assert_eq!(left, 0, "state_json still present");
    }
    assert_eq!(
        count(db, backend, "SELECT COUNT(*) AS n FROM identities").await,
        1
    );
    let kept: String = query_one(db, backend, "SELECT uid FROM identities")
        .await
        .try_get("", "uid")
        .expect("uid");
    assert_eq!(
        kept, "u-owner",
        "the orphan identity is dropped, the linked one kept"
    );
}
