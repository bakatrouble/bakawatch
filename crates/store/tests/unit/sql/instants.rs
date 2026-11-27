//! The account, identity, and audit instants: an `OffsetDateTime` written to
//! the date-time columns reads back unchanged, on both backends.

use bakawatch_schema::audit::AuditAction;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_store::Store;
use bakawatch_store::repos::audit::AuditEntry;
use bakawatch_store::repos::identities::{ClaimOidcOutcome, NewOidcAccount};
use bakawatch_store::sql::SqlStore;
use bakawatch_store::test_helpers::{live_sql, live_valkey};

#[tokio::test]
async fn instants_round_trip_on_sqlite() {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    instants_round_trip(&valkey.store, sql).await;
}

/// The same check on a scratch Postgres database (SKIP when the URL is unset).
#[tokio::test]
async fn instants_round_trip_on_postgres() {
    let Some(base) = bakawatch_store::test_helpers::postgres_test_base_url() else {
        eprintln!("SKIP: BAKAWATCH_TEST_POSTGRES_URL unset");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!("bw_instants_{}_{nanos:x}", std::process::id());
    let url = bakawatch_store::test_helpers::postgres_scratch_url(&base, &name)
        .await
        .expect("scratch database");
    let valkey = live_valkey().await;
    let sql = SqlStore::connect(&url, valkey.store.clone())
        .await
        .expect("connect");
    instants_round_trip(&valkey.store, sql).await;
    bakawatch_store::test_helpers::drop_postgres_scratch(&base, &name).await;
}

async fn instants_round_trip(valkey: &bakawatch_store::valkey::Store, sql: SqlStore) {
    let store = Store::from_parts(valkey.clone(), sql);
    let linked = from_unix_millis(1_700_000_000_000);
    let uid = bakawatch_store::repos::accounts::new_uid();
    let outcome = store
        .admin
        .claim_oidc_account(NewOidcAccount {
            provider: "oidc",
            subject: "sub-instants",
            uid: &uid,
            username: "Instants",
            created_at: linked,
        })
        .await
        .expect("claim");
    assert_eq!(outcome, ClaimOidcOutcome::Created);

    let account = store
        .admin
        .find_by_uid(&uid)
        .await
        .expect("read account")
        .expect("account row");
    assert_eq!(account.created_at, linked, "account created_at");

    let links = store
        .admin
        .load_identity_links(&uid)
        .await
        .expect("read links");
    assert_eq!(links.len(), 1, "one identity link");
    assert_eq!(links[0].linked_at, linked, "identity linked_at");

    let occurred = from_unix_millis(1_700_000_100_000);
    store
        .audit
        .append_audit(&AuditEntry {
            actor: "admin-1".to_owned(),
            action: AuditAction::Enable,
            target: uid.clone(),
            occurred_at: occurred,
        })
        .await
        .expect("append audit");
    let page = store.audit.list_audit(0, 100).await.expect("list audit");
    assert!(
        page.iter()
            .any(|entry| entry.target == uid && entry.occurred_at == occurred),
        "audit occurred_at reads back"
    );
}
