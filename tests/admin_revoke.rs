//! Session-revocation tests against the live store: `revoke_all_sessions`
//! drops the target's session records (in Valkey, through the real
//! `ValkeySessionStore`) and its session index.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use tower_sessions::SessionStore as _;

use bakawatch_auth::admin::revoke_all_sessions;
use bakawatch_auth::session::store::ValkeySessionStore;
use bakawatch_store::repos::accounts::RegisterOutcome;
use bakawatch_store::test_helpers::live_store;

fn owned_record(uid: &str) -> tower_sessions::session::Record {
    let mut data = std::collections::HashMap::new();
    data.insert("uid".to_owned(), serde_json::Value::String(uid.to_owned()));
    tower_sessions::session::Record {
        id: tower_sessions::session::Id::default(),
        data,
        expiry_date: time::OffsetDateTime::now_utc() + time::Duration::days(30),
    }
}

#[tokio::test]
async fn revoke_all_sessions_drops_records_and_index() {
    let store = live_store().await;
    let uid = match store
        .accounts
        .create_account("RevokeMe", "hash")
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let sessions = ValkeySessionStore::new(store.clone());
    let mut ids = Vec::new();
    for _ in 0..3 {
        let record = owned_record(&uid);
        sessions.save(&record).await.unwrap();
        store
            .accounts
            .track_session(&uid, &record.id.to_string())
            .await
            .unwrap();
        ids.push(record.id);
    }
    // Index litter (no record behind it) is dropped too.
    store.accounts.track_session(&uid, "litter").await.unwrap();
    revoke_all_sessions(&store, &uid).await.expect("revoke");
    for id in &ids {
        assert!(sessions.load(id).await.unwrap().is_none(), "record gone");
    }
    assert!(
        store
            .accounts
            .live_session_ids(&uid)
            .await
            .unwrap()
            .is_empty(),
        "index gone"
    );
}
