use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tower_sessions::MemoryStore;

use super::*;
use crate::auth::accounts::{
    AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, StoredAccount, register_account,
};
use crate::routes::admin_store::AdminBackend;

use crate::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use crate::auth::sessions::{login_session, test_session};
use crate::realtime::state::{Role, create_room_state};
use serde_json::Value;

/// In-memory [`AdminBackend`]: accounts delegate to
/// [`KevyStore`]; rooms live in the in-process test backend.
#[derive(Debug, Clone, Default)]
struct FakeMyRoomsBackend {
    accounts: KevyStore,
    rooms: Arc<Mutex<HashMap<String, crate::realtime::state::RoomState>>>,
    owner_rooms: Arc<Mutex<HashMap<String, std::collections::HashSet<String>>>>,
}

impl FakeMyRoomsBackend {
    fn put_room(&self, state: &crate::realtime::state::RoomState) {
        self.rooms
            .lock()
            .expect("fake rooms lock")
            .insert(state.room_id.clone(), state.clone());
        if state.owner_kind == crate::realtime::state::OwnerKind::User {
            self.owner_rooms
                .lock()
                .expect("fake owner index lock")
                .entry(state.owner_id.clone())
                .or_default()
                .insert(state.room_id.clone());
        }
    }
}

impl AccountStore for FakeMyRoomsBackend {
    type Error = String;

    async fn claim_account(&self, new: NewAccount<'_>) -> Result<ClaimOutcome, Self::Error> {
        self.accounts.claim_account(new).await
    }

    async fn lookup_uid(&self, name_key: &str) -> Result<Option<String>, Self::Error> {
        self.accounts.lookup_uid(name_key).await
    }

    async fn load_account(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        self.accounts.load_account(uid).await
    }
}

impl OidcStore for FakeMyRoomsBackend {
    async fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, Self::Error> {
        self.accounts.lookup_identity(provider, sub).await
    }

    async fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> Result<ClaimOidcOutcome, Self::Error> {
        self.accounts.claim_oidc_account(new).await
    }

    async fn load_identities(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        self.accounts.load_identities(uid).await
    }
}

impl AdminBackend for FakeMyRoomsBackend {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        Ok(Vec::new())
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        AdminBackend::set_site_role(&self.accounts, uid, role).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AdminBackend::set_disabled(&self.accounts, uid, disabled).await
    }

    async fn live_session_ids(&self, _uid: &str) -> Result<Vec<String>, Self::Error> {
        Ok(Vec::new())
    }

    async fn forget_session(&self, _uid: &str, _sid: &str) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn append_audit(&self, _entry_json: &str) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn list_room_states(
        &self,
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .values()
            .cloned()
            .collect())
    }

    async fn list_owned_room_states(
        &self,
        uid: &str,
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
        // Mirrors the production path: the owner index set, then only
        // those states in one pass.
        let ids: Vec<String> = self
            .owner_rooms
            .lock()
            .expect("fake owner index lock")
            .get(uid)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        let rooms = self.rooms.lock().expect("fake rooms lock");
        let is_owned = |saved: &&crate::realtime::state::RoomState| {
            saved.owner_kind == crate::realtime::state::OwnerKind::User && saved.owner_id == uid
        };
        Ok(ids
            .iter()
            .filter_map(|id| rooms.get(id))
            .filter(is_owned)
            .cloned()
            .collect())
    }
}

/// SYNC-162 repositories: the account rows delegate to the in-process
/// test backend, the rooms to the fake maps above.
impl crate::storage::AccountRepo for FakeMyRoomsBackend {
    type Error = String;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        register_account(self, username, password_hash).await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        crate::auth::accounts::find_account_by_name(self, username).await
    }

    async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        self.accounts.load_account(uid).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AdminBackend::set_disabled(&self.accounts, uid, disabled).await
    }

    async fn password_hash(&self, uid: &str) -> Result<Option<String>, Self::Error> {
        Ok(self
            .accounts
            .load_account(uid)
            .await?
            .map(|row| row.password_hash))
    }

    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        self.accounts
            .hset(&crate::store::keys::user(uid), "password_hash", hash);
        Ok(())
    }
}

impl crate::storage::RoomRegistry for FakeMyRoomsBackend {
    type Error = String;

    async fn register_room(
        &self,
        reg: crate::storage::RoomRegistration<'_>,
    ) -> Result<Option<crate::realtime::state::RoomState>, Self::Error> {
        let slug = reg.slug.trim().to_lowercase();
        if slug.is_empty() || slug.len() > 128 {
            return Ok(None);
        }
        let mut rooms = self.rooms.lock().expect("fake rooms lock");
        if rooms.contains_key(&slug) {
            return Ok(None);
        }
        let mut state = crate::realtime::state::create_room_state(
            &slug,
            reg.owner_id,
            reg.owner_kind,
            reg.now_ms,
        );
        state.permanent = reg.permanent;
        state.display_name = reg.display_name.map(str::to_owned);
        rooms.insert(slug.clone(), state.clone());
        drop(rooms);
        if reg.owner_kind == crate::realtime::state::OwnerKind::User {
            self.owner_rooms
                .lock()
                .expect("fake owner index lock")
                .entry(reg.owner_id.to_owned())
                .or_default()
                .insert(slug);
        }
        Ok(Some(state))
    }

    async fn find_room(
        &self,
        slug: &str,
    ) -> Result<Option<crate::realtime::state::RoomState>, Self::Error> {
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(slug)
            .cloned())
    }

    async fn list_owned_rooms(
        &self,
        uid: &str,
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
        AdminBackend::list_owned_room_states(self, uid).await
    }

    async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
        let owner = self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(room_id)
            .filter(|state| state.owner_kind == crate::realtime::state::OwnerKind::User)
            .map(|state| state.owner_id.clone());
        self.rooms.lock().expect("fake rooms lock").remove(room_id);
        if let Some(uid) = owner
            && let Some(set) = self
                .owner_rooms
                .lock()
                .expect("fake owner index lock")
                .get_mut(&uid)
        {
            set.remove(room_id);
        }
        Ok(())
    }

    async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .values()
            .filter(|state| {
                state
                    .empty_since_ms
                    .is_some_and(|since| since <= empty_older_than_ms)
            })
            .cloned()
            .collect())
    }
}

async fn account_in(backend: &FakeMyRoomsBackend, username: &str) -> (Session, String) {
    let uid = match register_account(backend, username, "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    (session, uid)
}

async fn call(backend: FakeMyRoomsBackend, session: Session) -> (StatusCode, Value) {
    let state = MyRoomsState::new(backend);
    let response = list_my_rooms(State(state), session).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).expect("json body"))
}

use super::kevy_store::KevyStore;
#[tokio::test]
async fn anonymous_request_is_401() {
    let backend = FakeMyRoomsBackend::default();
    let (status, body) = call(backend, test_session(MemoryStore::default())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "unauthenticated");
}

#[tokio::test]
async fn owner_sees_own_rooms_only() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    let (_, other_uid) = account_in(&backend, "Bob").await;
    let mut own = create_room_state("own-room", &uid, OwnerKind::User, 2000);
    own.room_security.join_password_hash = Some("phc-hash".to_owned());
    own.room_security.default_join_role = Role::Moderator;
    backend.put_room(&own);
    backend.put_room(&create_room_state(
        "other-room",
        &other_uid,
        OwnerKind::User,
        3000,
    ));
    backend.put_room(&create_room_state(
        "anon-room",
        "anon-1",
        OwnerKind::Anonymous,
        4000,
    ));
    // Same owner id but anonymous-owned: never listed.
    backend.put_room(&create_room_state(
        "anon-mine",
        &uid,
        OwnerKind::Anonymous,
        5000,
    ));

    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["rooms"],
        json!([{
            "roomId": "own-room",
            "createdAt": 2000,
            "hasPassword": true,
            "defaultJoinRole": "moderator",
            "permanent": true,
        }])
    );
}

#[tokio::test]
async fn rows_carry_display_name_when_set() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    let mut named = create_room_state("named-room", &uid, OwnerKind::User, 2000);
    named.display_name = Some("Cozy Lounge".to_owned());
    backend.put_room(&named);
    backend.put_room(&create_room_state(
        "plain-room",
        &uid,
        OwnerKind::User,
        1000,
    ));

    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["rooms"],
        json!([
            {
                "roomId": "named-room",
                "displayName": "Cozy Lounge",
                "createdAt": 2000,
                "hasPassword": false,
                "defaultJoinRole": "guest",
                "permanent": true,
            },
            {
                "roomId": "plain-room",
                "createdAt": 1000,
                "hasPassword": false,
                "defaultJoinRole": "guest",
                "permanent": true,
            },
        ])
    );
}

#[tokio::test]
async fn rows_carry_permanent() {
    use crate::realtime::slugs::generate_random_slug;
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    // Custom slug: permanent even without the flag (migration rule).
    let custom = create_room_state("my-room", &uid, OwnerKind::User, 2000);
    // Random shape: the flag decides.
    let mut temp = create_room_state(&generate_random_slug(), &uid, OwnerKind::User, 1000);
    temp.permanent = false;
    backend.put_room(&custom);
    backend.put_room(&temp);
    let temp_id = temp.room_id.clone();

    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    let by_id = |id: &str| {
        body["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["roomId"] == id)
            .cloned()
            .expect("row present")
    };
    assert_eq!(by_id("my-room")["permanent"], json!(true));
    assert_eq!(by_id(&temp_id)["permanent"], json!(false));
}

#[tokio::test]
async fn rows_sort_newest_first() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    for (slug, at) in [("old-room", 1000), ("new-room", 3000), ("mid-room", 2000)] {
        backend.put_room(&create_room_state(slug, &uid, OwnerKind::User, at));
    }
    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    let slugs: Vec<&str> = body["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["roomId"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, vec!["new-room", "mid-room", "old-room"]);
    for row in body["rooms"].as_array().unwrap() {
        assert_eq!(row["hasPassword"], json!(false));
        assert_eq!(row["defaultJoinRole"], json!("guest"));
    }
}

#[tokio::test]
async fn list_caps_at_200_newest() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    for n in 0..205 {
        backend.put_room(&create_room_state(
            &format!("room-{n:03}"),
            &uid,
            OwnerKind::User,
            n,
        ));
    }
    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    let rooms = body["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 200);
    assert_eq!(rooms[0]["roomId"], json!("room-204"));
    assert_eq!(rooms[199]["roomId"], json!("room-005"));
}

#[tokio::test]
async fn disabled_account_is_401() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Dave").await;
    AdminBackend::set_disabled(&backend.accounts, &uid, true)
        .await
        .unwrap();
    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "unauthenticated");
}
