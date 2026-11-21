use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use tower_sessions::MemoryStore;

use super::*;
use crate::auth::accounts::PasswordStore;
use crate::auth::accounts::{
    AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, StoredAccount, register_account,
};

use crate::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use crate::auth::sessions::{login_session, test_session};
use crate::realtime::state::{OwnerKind, Participant, Role, create_room_state};
use serde_json::Value;

/// In-memory [`AdminBackend`] for tests: accounts delegate to
/// [`KevyStore`]; rooms live in the in-process test backend.
/// ghost index entry (no state) can model a deleted-but-indexed room.
#[derive(Debug, Clone, Default)]
struct FakeAdminBackend {
    accounts: KevyStore,
    rooms: Arc<Mutex<HashMap<String, crate::realtime::state::RoomState>>>,
    index: Arc<Mutex<HashSet<String>>>,
}

impl FakeAdminBackend {
    fn put_room(&self, state: &crate::realtime::state::RoomState) {
        self.rooms
            .lock()
            .expect("fake rooms lock")
            .insert(state.room_id.clone(), state.clone());
        self.index
            .lock()
            .expect("fake index lock")
            .insert(state.room_id.clone());
    }

    fn index_ghost(&self, room_id: &str) {
        self.index
            .lock()
            .expect("fake index lock")
            .insert(room_id.to_owned());
    }
}

impl AccountStore for FakeAdminBackend {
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

impl OidcStore for FakeAdminBackend {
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

impl AdminBackend for FakeAdminBackend {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        AdminBackend::list_accounts(&self.accounts).await
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        AdminBackend::set_site_role(&self.accounts, uid, role).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AdminBackend::set_disabled(&self.accounts, uid, disabled).await
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        PasswordStore::live_session_ids(&self.accounts, uid).await
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        PasswordStore::forget_session(&self.accounts, uid, sid).await
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        let _ = entry_json;
        Ok(())
    }

    async fn list_room_states(
        &self,
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
        let ids: Vec<String> = self
            .index
            .lock()
            .expect("fake index lock")
            .iter()
            .cloned()
            .collect();
        let rooms = self.rooms.lock().expect("fake rooms lock");
        let mut out = Vec::new();
        for id in ids {
            match rooms.get(&id) {
                Some(state) => out.push(state.clone()),
                None => {
                    tracing::warn!(room_id = %id, "admin rooms: index entry without state, skipping")
                }
            }
        }
        Ok(out)
    }
}

/// SYNC-162 repositories: the account rows delegate to the in-process
/// test backend; the audit list is a no-op like the [`AdminBackend`]
/// writer above.
impl crate::storage::AccountRepo for FakeAdminBackend {
    type Error = String;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        register_account(&self.accounts, username, password_hash).await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        crate::auth::accounts::find_account_by_name(&self.accounts, username).await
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
        self.accounts.hset(
            &crate::storage::valkey::keys::user(uid),
            "password_hash",
            hash,
        );
        Ok(())
    }

    async fn set_display_name(&self, uid: &str, name: Option<&str>) -> Result<(), Self::Error> {
        self.accounts.hset(
            &crate::storage::valkey::keys::user(uid),
            "displayName",
            name.unwrap_or(""),
        );
        Ok(())
    }

    async fn delete_account(&self, uid: &str) -> Result<bool, Self::Error> {
        crate::storage::AccountRepo::delete_account(&self.accounts, uid).await
    }
}

impl crate::storage::AuditLog for FakeAdminBackend {
    type Error = String;

    async fn append_audit(&self, _entry_json: &str) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn list_audit(&self, _offset: usize, _limit: usize) -> Result<Vec<String>, Self::Error> {
        Ok(Vec::new())
    }
}

async fn admin_backend() -> (FakeAdminBackend, tower_sessions::Session) {
    let backend = FakeAdminBackend::default();
    let uid = match register_account(&backend, "Root", "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    AdminBackend::set_site_role(&backend.accounts, &uid, "admin")
        .await
        .unwrap();
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    (backend, session)
}

async fn user_session(backend: &FakeAdminBackend) -> tower_sessions::Session {
    let uid = match register_account(backend, "Guest", "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    session
}

async fn call(
    backend: FakeAdminBackend,
    session: tower_sessions::Session,
    limit: u64,
    offset: u64,
) -> (StatusCode, Value) {
    let state = AdminState::new(backend, MemoryStore::default());
    let response = list_rooms(State(state), session, Query(ListQuery { limit, offset })).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).expect("json body"))
}

use crate::test_support::KevyStore;
#[tokio::test]
async fn no_session_is_401() {
    let (backend, _) = admin_backend().await;
    backend.put_room(&create_room_state("a-room", "u1", OwnerKind::User, 1000));
    let session = test_session(MemoryStore::default());
    let (status, body) = call(backend, session, 50, 0).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "unauthenticated");
}

#[tokio::test]
async fn non_admin_is_403() {
    let (backend, _) = admin_backend().await;
    backend.put_room(&create_room_state("a-room", "u1", OwnerKind::User, 1000));
    let session = user_session(&backend).await;
    let (status, body) = call(backend, session, 50, 0).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
}

#[tokio::test]
async fn pages_total_and_sorts_by_slug() {
    let (backend, session) = admin_backend().await;
    for slug in ["c-room", "a-room", "b-room"] {
        backend.put_room(&create_room_state(slug, "owner-1", OwnerKind::User, 1000));
    }
    backend.index_ghost("ghost-room");
    let (status, body) = call(backend.clone(), session.clone(), 2, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 3, "ghost index entry is skipped");
    let slugs: Vec<&str> = body["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, vec!["a-room", "b-room"]);
    let (status, body) = call(backend, session, 2, 2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 3);
    let slugs: Vec<&str> = body["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, vec!["c-room"]);
}

#[tokio::test]
async fn limit_clamps_to_max_and_offset_past_end_is_empty() {
    let (backend, session) = admin_backend().await;
    backend.put_room(&create_room_state("a-room", "u1", OwnerKind::User, 1000));
    let (status, body) = call(backend.clone(), session.clone(), 500, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    assert_eq!(body["rooms"].as_array().unwrap().len(), 1);
    let (status, body) = call(backend, session, 50, 99).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    assert!(body["rooms"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn missing_state_only_gives_empty_list() {
    let (backend, session) = admin_backend().await;
    backend.index_ghost("ghost-room");
    let (status, body) = call(backend, session, 50, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, serde_json::json!({ "rooms": [], "total": 0 }));
}

#[tokio::test]
async fn row_shape_matches_the_contract() {
    let (backend, session) = admin_backend().await;
    let mut saved = create_room_state(
        "my-room",
        "owner-9",
        OwnerKind::Anonymous,
        1_700_000_000_111,
    );
    crate::realtime::state::add_participant(
        &mut saved,
        "owner-9",
        Participant::new(Role::Owner, 1_700_000_000_112),
        1_700_000_000_112,
    );
    crate::realtime::state::add_participant(
        &mut saved,
        "guest-1",
        Participant::new(Role::Guest, 1_700_000_000_113),
        1_700_000_000_113,
    );
    backend.put_room(&saved);
    let (status, body) = call(backend, session, 50, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    assert_eq!(
        body["rooms"],
        serde_json::json!([{
            "id": "my-room",
            "slug": "my-room",
            "ownerId": "owner-9",
            "ownerKind": "anonymous",
            "participantCount": 2,
            "createdAt": 1_700_000_000_111i64,
        }])
    );
}
