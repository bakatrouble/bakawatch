//! The audit trim: an append keeps the newest `AUDIT_ADMIN_MAX_ENTRIES` rows
//! by id, on both backends. The rows past the cap are inserted in bulk so
//! the check is quick; the trim itself is the same statement the append runs.

use bakawatch_schema::audit::AuditAction;
use bakawatch_store::Store;
use bakawatch_store::repos::admin::AUDIT_ADMIN_MAX_ENTRIES;
use bakawatch_store::repos::audit::AuditEntry;
use bakawatch_store::sql::entities::audit;
use bakawatch_store::test_helpers::{live_sql, live_valkey};
use sea_orm::{EntityTrait, Set};

#[tokio::test]
async fn audit_trim_keeps_the_newest_rows() {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    trim_keeps_the_newest(&valkey.store, sql).await;
}

/// The same check on a scratch Postgres database (SKIP when the URL is unset).
#[tokio::test]
async fn audit_trim_keeps_the_newest_rows_on_postgres() {
    let Some(base) = bakawatch_store::test_helpers::postgres_test_base_url() else {
        eprintln!("SKIP: BAKAWATCH_TEST_POSTGRES_URL unset");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!("bw_trim_{}_{nanos:x}", std::process::id());
    let url = bakawatch_store::test_helpers::postgres_scratch_url(&base, &name)
        .await
        .expect("scratch database");
    let valkey = live_valkey().await;
    let sql = bakawatch_store::sql::SqlStore::connect(&url, valkey.store.clone())
        .await
        .expect("connect");
    trim_keeps_the_newest(&valkey.store, sql).await;
    bakawatch_store::test_helpers::drop_postgres_scratch(&base, &name).await;
}

async fn trim_keeps_the_newest(
    valkey: &bakawatch_store::valkey::Store,
    sql: bakawatch_store::sql::SqlStore,
) {
    let store = Store::from_parts(valkey.clone(), sql.clone());
    let extra = 50;
    let total = AUDIT_ADMIN_MAX_ENTRIES + extra;
    let rows: Vec<audit::ActiveModel> = (0..total)
        .map(|n| audit::ActiveModel {
            actor: Set("cli".to_owned()),
            action: Set(AuditAction::Create),
            target: Set(format!("entry-{n}")),
            occurred_at: Set(time::OffsetDateTime::from_unix_timestamp(
                1_700_000_000 + i64::try_from(n).expect("small"),
            )
            .expect("in range")),
            ..Default::default()
        })
        .collect();
    for chunk in rows.chunks(500) {
        audit::Entity::insert_many(chunk.to_vec())
            .exec(sql.db())
            .await
            .expect("bulk insert");
    }
    let newest = AuditEntry {
        actor: "admin-1".to_owned(),
        action: AuditAction::RoomDelete,
        target: "last".to_owned(),
        occurred_at: bakawatch_schema::instant::from_unix_millis(1_800_000_000_000),
    };
    store.audit.append_audit(&newest).await.expect("append");
    let entries = store
        .audit
        .list_audit(0, AUDIT_ADMIN_MAX_ENTRIES + 100)
        .await
        .expect("list");
    assert_eq!(entries.len(), AUDIT_ADMIN_MAX_ENTRIES, "capped");
    assert_eq!(entries.first().map(|e| e.target.as_str()), Some("entry-51"));
    assert_eq!(
        entries.last(),
        Some(&newest),
        "the appended entry is kept, last"
    );
}
