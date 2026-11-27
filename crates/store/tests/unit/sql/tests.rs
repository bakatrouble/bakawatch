//! SQL contract tests: the shared suite on a fresh SQLite file
//! and on a scratch Postgres database.
//!
//! Each SQLite run gets its own temp-dir database; each Postgres run gets
//! its own scratch database inside the server named by
//! `BAKAWATCH_TEST_POSTGRES_URL` (e.g.
//! `postgres://user:pass@127.0.0.1:5432/bakawatch_test`), created before
//! the run and dropped after, so runs never see each other's data. No
//! Valkey is needed: the suite only exercises the SQL-backed halves.
//! [`run_storage_contract`](bakawatch_store::sql::contract::run_storage_contract)
//! then proves the same behaviour on every SQL backend.
//!
//! Without `BAKAWATCH_TEST_POSTGRES_URL` the Postgres test prints SKIP and
//! passes; nothing about Postgres is asserted in that case.

use bakawatch_store::sql::contract::{run_concurrent_renames, run_storage_contract};

#[tokio::test]
async fn storage_contract_holds_for_sql_backend() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = bakawatch_store::test_helpers::connect_sqlite_test(&dir.path().join("contract.db"))
        .await
        .expect("sqlite connect plus migrations");
    run_storage_contract(&store)
        .await
        .expect("storage contract");
}

/// The OIDC login flow through SQL: find-or-create creates the account and
/// the identity link, a second login finds it, and the link unlinks.
#[tokio::test]
async fn oidc_login_flow_creates_finds_and_links_through_sql() {
    use bakawatch_store::repos::identities::{
        FindOrCreateOutcome, LinkOutcome, UnlinkOutcome, find_or_create_account,
    };

    let dir = tempfile::tempdir().expect("tempdir");
    let store =
        bakawatch_store::test_helpers::connect_sqlite_test(&dir.path().join("oidc-flow.db"))
            .await
            .expect("sqlite connect plus migrations");

    // First login with no linked identity creates an OIDC-only account.
    let uid = match find_or_create_account(&store, Some("Olivia"), "oidc-sub-1")
        .await
        .expect("create")
    {
        FindOrCreateOutcome::Created { account } => {
            assert_eq!(account.username, "Olivia");
            assert!(!account.has_password);
            account.uid
        }
        FindOrCreateOutcome::Found { .. } => panic!("first login must create"),
    };

    // Same sub with a different username hint finds the linked account:
    // no new account, no email merge involved.
    match find_or_create_account(&store, Some("SomeoneElse"), "oidc-sub-1")
        .await
        .expect("find")
    {
        FindOrCreateOutcome::Found { account } => assert_eq!(account.uid, uid),
        FindOrCreateOutcome::Created { .. } => panic!("linked login must find"),
    }

    // The link reads back through the identity repo and the OIDC store.
    assert_eq!(
        store
            .lookup_identity("oidc", "oidc-sub-1")
            .await
            .expect("lookup"),
        Some(uid.clone())
    );
    assert!(
        store
            .load_identities(&uid)
            .await
            .expect("identities")
            .contains(&"oidc".to_owned())
    );

    // Unlink drops the link; the account row survives and relinks cleanly.
    assert_eq!(
        store.unlink_identity("oidc", &uid).await.expect("unlink"),
        UnlinkOutcome::Removed
    );
    assert_eq!(
        store
            .lookup_identity("oidc", "oidc-sub-1")
            .await
            .expect("lookup after unlink"),
        None
    );
    assert_eq!(
        store
            .link_identity("oidc", "oidc-sub-1", &uid)
            .await
            .expect("relink"),
        LinkOutcome::Linked
    );
    assert_eq!(
        store
            .lookup_identity("oidc", "oidc-sub-1")
            .await
            .expect("lookup after relink"),
        Some(uid)
    );
}

/// Postgres flavour of the shared suite: a scratch database
/// per run, dropped afterwards. Needs a reachable server; set
/// `BAKAWATCH_TEST_POSTGRES_URL` to e.g.
/// `postgres://user:pass@127.0.0.1:5432/bakawatch_test`.
#[tokio::test]
async fn storage_contract_holds_for_postgres_backend() {
    let Some(base_url) = bakawatch_store::test_helpers::postgres_test_base_url()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
    else {
        println!(
            "SKIP postgres contract: BAKAWATCH_TEST_POSTGRES_URL is unset; set it to e.g. \
             postgres://user:pass@127.0.0.1:5432/bakawatch_test to run"
        );
        return;
    };
    let scratch = format!(
        "bakawatch_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    );
    let store = bakawatch_store::test_helpers::connect_postgres_scratch(&base_url, &scratch)
        .await
        .expect("create scratch postgres database");
    let outcome = run_storage_contract(&store).await;
    bakawatch_store::test_helpers::drop_postgres_scratch(&base_url, &scratch).await;
    outcome.expect("storage contract");
}

/// Concurrent renames and claims on one SQLite file: every operation
/// completes. A read-then-write transaction that starts deferred fails at its
/// write upgrade with `SQLITE_BUSY` under this load; the rename starts
/// `BEGIN IMMEDIATE` instead.
#[tokio::test]
async fn concurrent_renames_and_claims_complete_on_sqlite() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store =
        bakawatch_store::test_helpers::connect_sqlite_test(&dir.path().join("concurrent.db"))
            .await
            .expect("sqlite connect plus migrations");
    for round in 0..3 {
        run_concurrent_renames(&store, &format!("conc{round}"))
            .await
            .unwrap_or_else(|e| panic!("round {round}: {e}"));
    }
}
