//! SQL contract tests: the shared suite on a fresh SQLite file (SYNC-163)
//! and on a scratch Postgres database (SYNC-165).
//!
//! Each SQLite run gets its own temp-dir database; each Postgres run gets
//! its own scratch database inside the server named by
//! `BAKASYNC_TEST_POSTGRES_URL` (e.g.
//! `postgres://user:pass@127.0.0.1:5432/bakasync_test`), created before
//! the run and dropped after, so runs never see each other's data. No
//! Valkey is needed: the suite only exercises the SQL-backed halves.
//! [`run_storage_contract`](crate::contract::run_storage_contract)
//! then proves the same behaviour on every SQL backend.
//!
//! Without `BAKASYNC_TEST_POSTGRES_URL` the Postgres test prints SKIP and
//! passes; nothing about Postgres is asserted in that case.

use crate::contract::run_storage_contract;

#[tokio::test]
async fn storage_contract_holds_for_sql_backend() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = crate::test_helpers::connect_sqlite_test(&dir.path().join("contract.db"))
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
    use crate::IdentityRepo;
    use bakasync_domain::identities::{
        FindOrCreateOutcome, LinkOutcome, OidcLinkStore, OidcStore, UnlinkOutcome,
        find_or_create_account,
    };

    let dir = tempfile::tempdir().expect("tempdir");
    let store = crate::test_helpers::connect_sqlite_test(&dir.path().join("oidc-flow.db"))
        .await
        .expect("sqlite connect plus migrations");

    // First login with no linked identity creates an OIDC-only account.
    let uid = match find_or_create_account(&store, Some("Olivia"), "oidc-sub-1")
        .await
        .expect("create")
    {
        FindOrCreateOutcome::Created { account } => {
            assert_eq!(account.username, "Olivia");
            assert!(account.password_hash.is_empty());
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
            .find_identity("oidc", "oidc-sub-1")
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
        OidcLinkStore::unlink_identity(&store, "oidc", &uid)
            .await
            .expect("unlink"),
        UnlinkOutcome::Removed
    );
    assert_eq!(
        store
            .find_identity("oidc", "oidc-sub-1")
            .await
            .expect("lookup after unlink"),
        None
    );
    assert_eq!(
        OidcLinkStore::link_identity(&store, "oidc", "oidc-sub-1", &uid)
            .await
            .expect("relink"),
        LinkOutcome::Linked
    );
    assert_eq!(
        store
            .find_identity("oidc", "oidc-sub-1")
            .await
            .expect("lookup after relink"),
        Some(uid)
    );
}

/// Postgres flavour of the shared suite (SYNC-165): a scratch database
/// per run, dropped afterwards. Needs a reachable server; set
/// `BAKASYNC_TEST_POSTGRES_URL` to e.g.
/// `postgres://user:pass@127.0.0.1:5432/bakasync_test`.
#[tokio::test]
async fn storage_contract_holds_for_postgres_backend() {
    let base_url = match crate::test_helpers::postgres_test_base_url()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
    {
        Some(url) => url,
        None => {
            println!(
                "SKIP postgres contract: BAKASYNC_TEST_POSTGRES_URL is unset; set it to e.g. \
                 postgres://user:pass@127.0.0.1:5432/bakasync_test to run"
            );
            return;
        }
    };
    let scratch = format!(
        "bakasync_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    );
    let store = crate::test_helpers::connect_postgres_scratch(&base_url, &scratch)
        .await
        .expect("create scratch postgres database");
    let outcome = run_storage_contract(&store).await;
    crate::test_helpers::drop_postgres_scratch(&base_url, &scratch).await;
    outcome.expect("storage contract");
}
