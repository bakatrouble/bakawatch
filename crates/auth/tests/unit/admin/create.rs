use bakawatch_schema::audit::AuditAction;
use bakawatch_store::repos::admin::AUDIT_ADMIN_MAX_ENTRIES;
use bakawatch_store::repos::audit::AuditEntry;
use bakawatch_store::test_helpers::live_store;

// 10k+ SQL appends, each trimming the table: about 45 s, over the
// nextest 15 s terminate budget (`.config/nextest.toml`). Run explicitly
// with `cargo test --lib audit_append -- --ignored`. The store's own test
// (`audit_trim_keeps_the_newest_rows`) checks the same cap in bulk.
#[ignore = "about 45 s of SQL appends; over the nextest slow-test budget"]
#[tokio::test]
async fn audit_append_is_capped_at_the_admin_limit() {
    let store = live_store().await;
    for n in 0..(AUDIT_ADMIN_MAX_ENTRIES + 50) {
        let entry = AuditEntry {
            actor: "cli".to_owned(),
            action: AuditAction::Create,
            target: format!("entry-{n}"),
            occurred_at: bakawatch_schema::instant::from_unix_millis(1_700_000_000_000),
        };
        store.admin.append_audit(&entry).await.unwrap();
    }
    let entries = store
        .admin
        .list_audit(0, AUDIT_ADMIN_MAX_ENTRIES + 100)
        .await
        .unwrap();
    assert_eq!(entries.len(), AUDIT_ADMIN_MAX_ENTRIES);
    // The oldest 50 are dropped; the newest entry is always kept.
    assert_eq!(entries.first().unwrap().target, "entry-50");
    assert_eq!(
        entries.last().unwrap().target,
        format!("entry-{}", AUDIT_ADMIN_MAX_ENTRIES + 49)
    );
}
