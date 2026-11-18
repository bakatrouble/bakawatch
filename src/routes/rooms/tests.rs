use tower_sessions::MemoryStore;

use super::*;
use crate::auth::accounts::{RegisterOutcome, register_account};
use crate::auth::sessions::{login_session, test_session};
use crate::media::proxy::RoomExists;
use crate::realtime::state::{OwnerKind, create_room_state};
use crate::store::keys;
use serde_json::Value;

/// Persist a room like the claim path does: state JSON, `room:index`,
/// and the owner's `user:{uid}:rooms` entry for user-owned rooms.
fn put_room(store: &KevyStore, state: &crate::realtime::state::RoomState) {
    store.set(
        &keys::room_state(&state.room_id),
        &serde_json::to_string(state).expect("state serializes"),
    );
    store.sadd(keys::room_index(), &state.room_id);
    if state.owner_kind == OwnerKind::User {
        store.sadd(&keys::user_rooms(&state.owner_id), &state.room_id);
    }
}

fn indexed(store: &KevyStore, room_id: &str) -> bool {
    store
        .set_members(keys::room_index())
        .contains(&room_id.to_owned())
}

impl RoomExists for KevyStore {
    async fn room_exists(
        &self,
        room_id: &str,
    ) -> Result<bool, crate::media::proxy::RoomCheckError> {
        Ok(self.has_key(&keys::room_state(room_id)))
    }
}

fn room_state(room: &str, owner: &str, kind: OwnerKind) -> Value {
    serde_json::to_value(create_room_state(room, owner, kind, 1_700_000_000_000))
        .expect("state json")
}

async fn account(username: &str) -> (KevyStore, Session, String) {
    let accounts = KevyStore::default();
    let uid = match register_account(&accounts, username, "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    (accounts, session, uid)
}

fn state(rooms: KevyStore, accounts: KevyStore) -> RoomsState<KevyStore, KevyStore> {
    RoomsState::new(rooms, accounts)
}

async fn call(
    state: RoomsState<KevyStore, KevyStore>,
    session: Session,
    room: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = delete_room_handler(
        State(state),
        session,
        Path(room.to_owned()),
        Json(serde_json::from_value(body).expect("request")),
    )
    .await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("json body")
    };
    (status, body)
}

use super::kevy_store::KevyStore;
#[tokio::test]
async fn owner_deletes_with_correct_confirm() {
    let (accounts, session, uid) = account("Owner").await;
    let rooms = KevyStore::default();
    put_room(
        &rooms,
        &create_room_state("my-room", &uid, OwnerKind::User, 1),
    );
    let (status, _) = call(
        state(rooms.clone(), accounts),
        session,
        "my-room",
        json!({ "confirm": "my-room" }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!rooms.has_key(&keys::room_state("my-room")));
    assert!(!indexed(&rooms, "my-room"));
}

#[tokio::test]
async fn wrong_confirm_is_400_and_keeps_the_room() {
    let (accounts, session, uid) = account("Owner").await;
    let rooms = KevyStore::default();
    put_room(
        &rooms,
        &create_room_state("my-room", &uid, OwnerKind::User, 1),
    );
    let (status, body) = call(
        state(rooms.clone(), accounts),
        session,
        "my-room",
        json!({ "confirm": "other-slug" }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({ "error": "confirm_mismatch" }));
    assert!(rooms.has_key(&keys::room_state("my-room")));
}

#[tokio::test]
async fn admin_deletes_and_writes_audit() {
    let (accounts, admin_session, admin_uid) = account("Root").await;
    crate::routes::admin_store::AdminBackend::set_site_role(&accounts, &admin_uid, "admin")
        .await
        .unwrap();
    let rooms = KevyStore::default();
    put_room(
        &rooms,
        &create_room_state("my-room", "owner-1", OwnerKind::User, 1),
    );
    let (status, _) = call(
        state(rooms.clone(), accounts),
        admin_session,
        "my-room",
        json!({ "confirm": "my-room" }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!rooms.has_key(&keys::room_state("my-room")));
    let audit = rooms.audit_entries();
    assert_eq!(audit.len(), 1);
    let entry: Value = serde_json::from_str(&audit[0]).expect("audit json");
    assert_eq!(entry["actor"], admin_uid);
    assert_eq!(entry["action"], "room.delete");
    assert_eq!(entry["target"], "my-room");
}

#[tokio::test]
async fn non_owner_non_admin_is_403() {
    let (accounts, session, _) = account("Guest").await;
    let rooms = KevyStore::default();
    put_room(
        &rooms,
        &create_room_state("my-room", "owner-1", OwnerKind::User, 1),
    );
    let (status, body) = call(
        state(rooms.clone(), accounts),
        session,
        "my-room",
        json!({ "confirm": "my-room" }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body, json!({ "error": "forbidden" }));
    assert!(rooms.has_key(&keys::room_state("my-room")));
}

#[tokio::test]
async fn unknown_room_is_404() {
    let (accounts, session, _) = account("Owner").await;
    let (status, body) = call(
        state(KevyStore::default(), accounts),
        session,
        "no-room",
        json!({ "confirm": "no-room" }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, json!({ "error": "room_not_found" }));
}

#[tokio::test]
async fn anonymous_owner_deletes_with_pair_and_frees_slug() {
    use crate::realtime::identity::hash_secret;
    let rooms = KevyStore::default();
    put_room(
        &rooms,
        &create_room_state("my-room", "anon-1", OwnerKind::Anonymous, 1),
    );
    rooms.hset(
        &keys::room_identity("my-room"),
        "anon-1",
        &hash_secret("s3cret"),
    );
    assert_ne!(hash_secret("s3cret"), "s3cret");
    let session = test_session(MemoryStore::default());
    let (status, _) = call(
        state(rooms.clone(), KevyStore::default()),
        session,
        "my-room",
        json!({ "confirm": "my-room", "userId": "anon-1", "userSecret": "s3cret" }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!rooms.has_key(&keys::room_state("my-room")));
    assert!(!rooms.has_key(&keys::room_identity("my-room")));
    assert!(!indexed(&rooms, "my-room"), "slug is free afterwards");
    assert!(!rooms.room_exists("my-room").await.expect("room check"));
}

#[tokio::test]
async fn proxy_room_exists_is_false_afterwards() {
    let (accounts, session, uid) = account("Owner").await;
    let rooms = KevyStore::default();
    put_room(
        &rooms,
        &create_room_state("my-room", &uid, OwnerKind::User, 1),
    );
    rooms.set(
        &keys::playlist_preview("p1"),
        &room_state("my-room", &uid, OwnerKind::User).to_string(),
    );
    rooms.sadd(&keys::playlist_room_previews("my-room"), "p1");
    assert!(rooms.room_exists("my-room").await.expect("room check"));
    let (status, _) = call(
        state(rooms.clone(), accounts),
        session,
        "my-room",
        json!({ "confirm": "my-room" }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!rooms.room_exists("my-room").await.expect("room check"));
    assert!(
        !rooms.has_key(&keys::playlist_preview("p1")),
        "room previews are removed"
    );
}
