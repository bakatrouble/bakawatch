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

use super::kevy_store::KevyStore;
#[tokio::test]
async fn revoke_all_sessions_drops_records_and_index() {
    use crate::auth::account_routes::PasswordStore;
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

#[test]
fn hgetall_parse_skips_gone_and_nameless_rows() {
    assert_eq!(stored_account_from_hgetall("u1", &[]), None);
    assert_eq!(
        stored_account_from_hgetall("u1", &["disabled".to_owned(), "false".to_owned()]),
        None
    );
    let row = stored_account_from_hgetall(
        "u1",
        &[
            "username".to_owned(),
            "Amy".to_owned(),
            "disabled".to_owned(),
            "true".to_owned(),
        ],
    )
    .expect("row");
    assert_eq!(row.username, "Amy");
    assert!(row.disabled);
    assert_eq!(row.site_role, SITE_ROLE_USER);
}
