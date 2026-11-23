//! Session → `Caller` mapping tests over the in-process [`SqlStore`],
//! against the real store instead of a second fake.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use tower_sessions::MemoryStore;

use bakawatch_auth::caller::{login_methods, session_account, session_caller, site_role_from_str};
use bakawatch_auth::sessions::{login_session, test_session};
use bakawatch_schema::room::caller::{Caller, SiteRole};
use bakawatch_store::accounts::{
    AccountStore as _, RegisterOutcome, StoredAccount, register_account,
};
use bakawatch_store::admin::AdminBackend;
use bakawatch_store::sql::SqlStore;
use bakawatch_store::test_helpers::{live_sql, live_valkey};

async fn stored(store: &SqlStore, username: &str, hash: &str) -> StoredAccount {
    let outcome = register_account(store, username, hash).await.unwrap();
    let uid = match outcome {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    store.load_account(&uid).await.unwrap().unwrap()
}

#[tokio::test]
async fn no_session_uid_means_anonymous() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let session = test_session(MemoryStore::default());
    assert_eq!(session_account(&store, &session).await.unwrap(), None);
    assert_eq!(session_caller(&store, &session).await.unwrap(), None);
}

#[tokio::test]
async fn account_maps_to_caller_with_user_role() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let row = stored(&store, "Alice", "hash").await;
    let session = test_session(MemoryStore::default());
    login_session(&session, &row.uid).await.unwrap();

    let caller = session_caller(&store, &session).await.unwrap().unwrap();
    assert_eq!(
        caller,
        Caller::Account {
            user_id: row.uid.clone(),
            site_role: SiteRole::User,
        }
    );
    assert_eq!(caller.user_id(), row.uid.as_str());
}

#[tokio::test]
async fn admin_role_carried_through() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let row = stored(&store, "Root", "hash").await;
    AdminBackend::set_site_role(&store, &row.uid, "admin")
        .await
        .unwrap();
    let session = test_session(MemoryStore::default());
    login_session(&session, &row.uid).await.unwrap();

    let caller = session_caller(&store, &session).await.unwrap().unwrap();
    assert_eq!(
        caller,
        Caller::Account {
            user_id: row.uid.clone(),
            site_role: SiteRole::Admin,
        }
    );
    // Unknown role strings never escalate.
    assert_eq!(site_role_from_str("superuser"), SiteRole::User);
}

#[tokio::test]
async fn disabled_account_resolves_to_anonymous() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let row = stored(&store, "Dave", "hash").await;
    AdminBackend::set_disabled(&store, &row.uid, true)
        .await
        .unwrap();
    let session = test_session(MemoryStore::default());
    login_session(&session, &row.uid).await.unwrap();

    assert_eq!(session_account(&store, &session).await.unwrap(), None);
    assert_eq!(session_caller(&store, &session).await.unwrap(), None);
}

#[tokio::test]
async fn unknown_uid_resolves_to_anonymous() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let session = test_session(MemoryStore::default());
    login_session(&session, "no-such-uid").await.unwrap();
    assert_eq!(session_caller(&store, &session).await.unwrap(), None);
}

#[tokio::test]
async fn login_methods_cover_local_and_oidc() {
    let mut local_only = StoredAccount {
        uid: "u1".to_owned(),
        username: "Alice".to_owned(),
        display_name: None,
        password_hash: "argon2id-hash".to_owned(),
        site_role: "user".to_owned(),
        disabled: false,
        created_at: "0".to_owned(),
    };
    assert_eq!(login_methods(&local_only, &[]), ["local"]);
    let oidc_only = StoredAccount {
        password_hash: String::new(),
        ..local_only.clone()
    };
    assert_eq!(
        login_methods(&oidc_only, &[]),
        [] as [std::string::String; 0]
    );
    assert_eq!(login_methods(&oidc_only, &["oidc".to_owned()]), ["oidc"]);
    local_only.password_hash = "argon2id-hash".to_owned();
    assert_eq!(
        login_methods(&local_only, &["oidc".to_owned(), "local".to_owned()]),
        ["local", "oidc"]
    );
    // Unknown members are ignored, never escalate.
    assert_eq!(
        login_methods(&oidc_only, &["superuser".to_owned()]),
        Vec::<String>::new()
    );
}
