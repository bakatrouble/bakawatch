//! The audit migration: `audits.entry` (opaque JSON) becomes typed columns.
//! Old-format rows are seeded at the schema before the migration; the checks
//! read every field back, on SQLite and on Postgres.

use bakawatch_schema::audit::AuditAction;
use bakawatch_store::sql::entities::audit;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, QueryOrder, Statement};

use super::queries::query_one;

/// Rows in the format the code wrote: a valid create, a valid room delete,
/// an entry that is not JSON, and an action outside the set. The last two
/// cannot be typed; the migration drops them.
pub(super) async fn seed_audits(db: &DatabaseConnection) {
    let entries = [
        r#"{"actor":"cli","action":"admin.create","target":"Bob","time":1700000000}"#,
        r#"{"actor":"admin-1","action":"room.delete","target":"my-room","time":1700000100}"#,
        "not json",
        r#"{"actor":"x","action":"admin.rename","target":"y","time":1}"#,
        r#"{"actor":"u1","action":"admin.set_role","target":"u2","time":1700000200}"#,
    ];
    for entry in entries {
        db.execute_unprepared(&format!("INSERT INTO audits (entry) VALUES ('{entry}')"))
            .await
            .expect("seed audit row");
    }
}

/// The typed rows after the migration: the three that fit, in id order, with
/// every field and the time as an instant.
pub(super) async fn check_audits(db: &DatabaseConnection, backend: DbBackend) {
    let rows = audit::Entity::find()
        .order_by_asc(audit::Column::Id)
        .all(db)
        .await
        .expect("audit rows");
    let got: Vec<(String, AuditAction, String, i64)> = rows
        .iter()
        .map(|row| {
            (
                row.actor.clone(),
                row.action,
                row.target.clone(),
                row.occurred_at.unix_timestamp(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (
                "cli".to_owned(),
                AuditAction::Create,
                "Bob".to_owned(),
                1_700_000_000
            ),
            (
                "admin-1".to_owned(),
                AuditAction::RoomDelete,
                "my-room".to_owned(),
                1_700_000_100
            ),
            (
                "u1".to_owned(),
                AuditAction::SetRole,
                "u2".to_owned(),
                1_700_000_200
            ),
        ],
        "typed rows; the unparseable and unknown-action rows are dropped"
    );
    let action: String = query_one(db, backend, "SELECT action FROM audits ORDER BY id LIMIT 1")
        .await
        .try_get("", "action")
        .expect("action text");
    assert_eq!(
        action, "admin.create",
        "the stored action is the dotted text"
    );
    let entry_gone = match backend {
        DbBackend::Postgres => db
            .query_one_raw(Statement::from_string(
                backend,
                "SELECT column_name FROM information_schema.columns \
                 WHERE table_name = 'audits' AND column_name = 'entry'"
                    .to_owned(),
            ))
            .await
            .expect("columns")
            .is_none(),
        _ => db
            .query_all_raw(Statement::from_string(
                backend,
                "SELECT name FROM pragma_table_info('audits') WHERE name = 'entry'".to_owned(),
            ))
            .await
            .expect("columns")
            .is_empty(),
    };
    assert!(entry_gone, "the entry column is dropped");
}
