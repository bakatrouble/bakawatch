use super::*;

fn owned_record(uid: &str) -> tower_sessions::session::Record {
    let mut data = std::collections::HashMap::new();
    data.insert("uid".to_owned(), serde_json::Value::String(uid.to_owned()));
    tower_sessions::session::Record {
        id: tower_sessions::session::Id::default(),
        data,
        expiry_date: time::OffsetDateTime::now_utc() + time::Duration::days(30),
    }
}

use crate::test_support::KevyStore;
#[tokio::test]
async fn revoke_all_sessions_drops_records_and_index() {
    use crate::auth::accounts::PasswordStore;
    use crate::auth::accounts::{RegisterOutcome, register_account};
    let backend = KevyStore::default();
    let uid = match register_account(&backend, "RevokeMe", "hash")
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let sessions = tower_sessions::MemoryStore::default();
    let mut ids = Vec::new();
    for _ in 0..3 {
        let record = owned_record(&uid);
        sessions.save(&record).await.unwrap();
        PasswordStore::track_session(&backend, &uid, &record.id.to_string())
            .await
            .unwrap();
        ids.push(record.id);
    }
    // Index litter (no record behind it) is dropped too.
    PasswordStore::track_session(&backend, &uid, "litter")
        .await
        .unwrap();
    revoke_all_sessions(&backend, &sessions, &uid)
        .await
        .expect("revoke");
    for id in &ids {
        assert!(sessions.load(id).await.unwrap().is_none(), "record gone");
    }
    assert!(
        PasswordStore::live_session_ids(&backend, &uid)
            .await
            .unwrap()
            .is_empty(),
        "index gone"
    );
}
