use super::layer::cookie_secure;
use bakasync_auth::session_store::{ValkeySessionStore, record_ttl_secs, record_uid, session_key};
use bakasync_auth::sessions::SESSION_TTL_DAYS;
use bakasync_auth::sessions::{destroy_session, login_session, session_user, test_session};
use bakasync_store::valkey::keys::user_sessions as user_sessions_key;
use time::OffsetDateTime;
use tower_sessions::{
    MemoryStore, SessionStore,
    session::{Id, Record},
};

#[test]
fn user_sessions_key_shape() {
    assert_eq!(user_sessions_key("u1"), "user:u1:sessions");
    assert_ne!(
        user_sessions_key("u1"),
        bakasync_store::valkey::keys::user("u1")
    );
    assert_ne!(
        user_sessions_key("u1"),
        bakasync_store::valkey::keys::user_identities("u1")
    );
}

#[test]
fn record_uid_reads_only_string_uids() {
    fn record_with(data: serde_json::Value) -> Record {
        let map: std::collections::HashMap<String, serde_json::Value> =
            serde_json::from_value(data).expect("test data is an object");
        Record {
            id: Id::default(),
            data: map,
            expiry_date: OffsetDateTime::now_utc() + time::Duration::days(SESSION_TTL_DAYS),
        }
    }
    // String uids (including empty) read through.
    assert_eq!(
        record_uid(&record_with(serde_json::json!({"uid": "u1"}))),
        Some("u1")
    );
    assert_eq!(
        record_uid(&record_with(serde_json::json!({"uid": ""}))),
        Some("")
    );
    // Missing or non-string uids degrade to anonymous.
    assert_eq!(record_uid(&record_with(serde_json::json!({}))), None);
    for bad in [
        serde_json::json!({"uid": 42}),
        serde_json::json!({"uid": true}),
        serde_json::json!({"uid": null}),
        serde_json::json!({"uid": ["u1"]}),
        serde_json::json!({"uid": {"id": "u1"}}),
    ] {
        assert_eq!(record_uid(&record_with(bad)), None);
    }
}

#[test]
fn secure_flag_follows_public_domain() {
    assert!(!cookie_secure(None));
    assert!(!cookie_secure(Some("")));
    assert!(!cookie_secure(Some("   ")));
    assert!(cookie_secure(Some("https://sync.example.com")));
    assert!(
        cookie_secure(Some("sync.example.com")),
        "bare domain is prod"
    );
    assert!(!cookie_secure(Some("http://localhost:3000")));
    assert!(!cookie_secure(Some("http://sync.example.com")));
}

#[tokio::test]
async fn login_destroy_roundtrip_on_fake_store() {
    // Simulates the middleware: persist the modified record, then
    // destroy. The guarantee is store-level invalidation — the
    // in-memory copy is per-request and discarded with the response.
    let store = MemoryStore::default();
    let session = test_session(store.clone());
    assert_eq!(session_user(&session).await, None);

    login_session(&session, "u1").await.unwrap();
    assert_eq!(session_user(&session).await.as_deref(), Some("u1"));
    session.save().await.unwrap();
    let id = session.id().expect("cycle_id assigns an id");
    assert!(store.load(&id).await.unwrap().is_some());

    destroy_session(&session).await.unwrap();
    assert!(store.load(&id).await.unwrap().is_none());
}

#[tokio::test]
async fn session_record_json_roundtrip_shape() {
    // The Valkey encoding is JSON with id/data/expiry_date; a record
    // that survives serde keeps its payload and id.
    let record = Record {
        id: Id::default(),
        data: std::collections::HashMap::default(),
        expiry_date: OffsetDateTime::now_utc() + time::Duration::days(SESSION_TTL_DAYS),
    };
    let json = serde_json::to_string(&record).unwrap();
    let back: Record = serde_json::from_str(&json).unwrap();
    assert_eq!(back, record);

    let store = MemoryStore::default();
    store.save(&record).await.unwrap();
    assert_eq!(store.load(&record.id).await.unwrap(), Some(record));
}

/// Live-Valkey one-step revoke (the `AdminBackend` fast path): saved
/// session records plus the index disappear, and the count comes back.
#[tokio::test]
async fn live_valkey_revoke_sessions_fast() {
    use bakasync_store::admin::AdminBackend;

    let store = bakasync_store::test_helpers::connect_test_store()
        .await
        .expect("connect to Valkey");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let uid = format!("revoke-{stamp}");
    let vstore = ValkeySessionStore::new(store.clone());
    let mut ids = Vec::new();
    for _ in 0..2 {
        let mut data = std::collections::HashMap::new();
        data.insert("uid".to_owned(), serde_json::Value::String(uid.clone()));
        let record = Record {
            id: Id::default(),
            data,
            expiry_date: OffsetDateTime::now_utc() + time::Duration::days(SESSION_TTL_DAYS),
        };
        vstore.save(&record).await.expect("save");
        ids.push(record.id);
    }
    let revoked = store.revoke_sessions_fast(&uid).await.expect("revoke");
    assert_eq!(revoked, Some(2));
    for id in &ids {
        assert!(vstore.load(id).await.expect("load").is_none());
    }
    let members = store
        .smembers(&user_sessions_key(&uid))
        .await
        .expect("index");
    assert_eq!(members, [] as [std::string::String; 0]);
}

#[test]
fn session_key_and_ttl_helpers_shape() {
    let record = Record {
        id: Id::default(),
        data: std::collections::HashMap::default(),
        expiry_date: OffsetDateTime::now_utc() + time::Duration::days(SESSION_TTL_DAYS),
    };
    assert_ne!(session_key(&record.id), "");
    assert!(record_ttl_secs(&record) > 0);
}
