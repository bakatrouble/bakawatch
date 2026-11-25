use bakawatch_store::cli_admin::AUDIT_ADMIN_MAX_ENTRIES;
use bakawatch_store::test_helpers::live_store;

// 10k+ SQL appends, each trimming the table: about 45 s, over the
// nextest 15 s terminate budget (`.config/nextest.toml`). Run explicitly
// with `cargo test --lib audit_append -- --ignored`.
#[ignore = "about 45 s of SQL appends; over the nextest slow-test budget"]
#[tokio::test]
async fn audit_append_is_capped_at_the_admin_limit() {
    let store = live_store().await;
    for n in 0..(AUDIT_ADMIN_MAX_ENTRIES + 50) {
        store
            .admin
            .append_audit(&format!("entry-{n}"))
            .await
            .unwrap();
    }
    let entries = store
        .admin
        .list_audit(0, AUDIT_ADMIN_MAX_ENTRIES + 100)
        .await
        .unwrap();
    assert_eq!(entries.len(), AUDIT_ADMIN_MAX_ENTRIES);
    // The oldest 50 are dropped; the newest entry is always kept.
    assert_eq!(entries.first().unwrap(), "entry-50");
    assert_eq!(
        entries.last().unwrap(),
        &format!("entry-{}", AUDIT_ADMIN_MAX_ENTRIES + 49)
    );
}
