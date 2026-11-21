//! `GET /api/me/rooms` handler tests over the in-process [`KevyStore`].
//!
//! Moved out of the `bakasync-api` crate (SYNC-208 step 7): the fake lives
//! in the monolith test support, so the handler tests run here against the
//! real `KevyStore` instead of a second fake.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use serde_json::Value;
use support::kevy_store::KevyStore;
use tower_sessions::{MemoryStore, Session};

use bakasync_api::auth::accounts::{
    AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, StoredAccount, register_account,
};
use bakasync_api::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use bakasync_api::auth::sessions::{login_session, test_session};
use bakasync_api::routes::rest::my_rooms::{MyRoomsState, list_my_rooms};
use bakasync_store::admin::AdminBackend;
use bakasync_ws::realtime::state::{OwnerKind, Participant, PlaylistItem, Role, create_room_state};
use serde_json::json;

/// In-memory [`AdminBackend`] for tests: accounts delegate to
/// [`KevyStore`]; rooms live in the in-process test backend.
#[derive(Debug, Clone, Default)]
struct FakeMyRoomsBackend {
    accounts: KevyStore,
    rooms: Arc<Mutex<HashMap<String, bakasync_ws::realtime::state::RoomState>>>,
    owner_rooms: Arc<Mutex<HashMap<String, std::collections::HashSet<String>>>>,
}

impl FakeMyRoomsBackend {
    fn put_room(&self, state: &bakasync_ws::realtime::state::RoomState) {
        self.rooms
            .lock()
            .expect("fake rooms lock")
            .insert(state.room_id.clone(), state.clone());
        if state.owner_kind == bakasync_ws::realtime::state::OwnerKind::User {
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
    ) -> Result<Vec<bakasync_ws::realtime::state::RoomState>, Self::Error> {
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
    ) -> Result<Vec<bakasync_ws::realtime::state::RoomState>, Self::Error> {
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
        let is_owned = |saved: &&bakasync_ws::realtime::state::RoomState| {
            saved.owner_kind == bakasync_ws::realtime::state::OwnerKind::User
                && saved.owner_id == uid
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
impl bakasync_store::AccountRepo for FakeMyRoomsBackend {
    type Error = String;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        register_account(self, username, password_hash).await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        bakasync_api::auth::accounts::find_account_by_name(self, username).await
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
            &bakasync_store::valkey::keys::user(uid),
            "password_hash",
            hash,
        );
        Ok(())
    }

    async fn set_display_name(&self, uid: &str, name: Option<&str>) -> Result<(), Self::Error> {
        self.accounts.hset(
            &bakasync_store::valkey::keys::user(uid),
            "displayName",
            name.unwrap_or(""),
        );
        Ok(())
    }

    async fn delete_account(&self, uid: &str) -> Result<bool, Self::Error> {
        bakasync_store::AccountRepo::delete_account(&self.accounts, uid).await
    }
}

impl bakasync_store::RoomRegistry for FakeMyRoomsBackend {
    type Error = String;

    async fn register_room(
        &self,
        reg: bakasync_store::RoomRegistration<'_>,
    ) -> Result<Option<bakasync_ws::realtime::state::RoomState>, Self::Error> {
        let slug = reg.slug.trim().to_lowercase();
        if slug.is_empty() || slug.len() > 128 {
            return Ok(None);
        }
        let mut rooms = self.rooms.lock().expect("fake rooms lock");
        if rooms.contains_key(&slug) {
            return Ok(None);
        }
        let mut state = bakasync_ws::realtime::state::create_room_state(
            &slug,
            reg.owner_id,
            reg.owner_kind,
            reg.now_ms,
        );
        state.permanent = reg.permanent;
        state.display_name = reg.display_name.map(str::to_owned);
        rooms.insert(slug.clone(), state.clone());
        drop(rooms);
        if reg.owner_kind == bakasync_ws::realtime::state::OwnerKind::User {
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
    ) -> Result<Option<bakasync_ws::realtime::state::RoomState>, Self::Error> {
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
    ) -> Result<Vec<bakasync_ws::realtime::state::RoomState>, Self::Error> {
        AdminBackend::list_owned_room_states(self, uid).await
    }

    async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
        let owner = self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(room_id)
            .filter(|state| state.owner_kind == bakasync_ws::realtime::state::OwnerKind::User)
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

    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<bakasync_store::RenameOutcome, Self::Error> {
        let old_slug = old_slug.trim().to_lowercase();
        let new_slug = new_slug.trim().to_lowercase();
        if old_slug.is_empty() {
            return Ok(bakasync_store::RenameOutcome::NotFound);
        }
        if new_slug.is_empty() {
            return Ok(bakasync_store::RenameOutcome::Taken);
        }
        let mut rooms = self.rooms.lock().expect("fake rooms lock");
        if old_slug == new_slug {
            let state = rooms.get(&old_slug).cloned();
            return Ok(match state {
                Some(state) => bakasync_store::RenameOutcome::Renamed(state.into()),
                None => bakasync_store::RenameOutcome::NotFound,
            });
        }
        if !rooms.contains_key(&old_slug) {
            return Ok(bakasync_store::RenameOutcome::NotFound);
        }
        if rooms.contains_key(&new_slug) {
            return Ok(bakasync_store::RenameOutcome::Taken);
        }
        let mut state = rooms.remove(&old_slug).expect("room exists");
        let owner_uid = (state.owner_kind == bakasync_ws::realtime::state::OwnerKind::User)
            .then(|| state.owner_id.clone());
        state.room_id = new_slug.clone();
        state.permanent = true;
        state.updated_at = now_ms;
        rooms.insert(new_slug.clone(), state.clone());
        drop(rooms);
        if let Some(uid) = owner_uid {
            let mut index = self.owner_rooms.lock().expect("fake owner index lock");
            if let Some(set) = index.get_mut(&uid) {
                set.remove(&old_slug);
                set.insert(new_slug);
            }
        }
        Ok(bakasync_store::RenameOutcome::Renamed(state.into()))
    }

    async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<bakasync_ws::realtime::state::RoomState>, Self::Error> {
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

impl bakasync_store::LiveRoomState for FakeMyRoomsBackend {
    type Error = String;

    async fn live_room_state(
        &self,
        slug: &str,
    ) -> Result<Option<bakasync_ws::realtime::state::RoomState>, Self::Error> {
        // The fake has no stale half: the stored states are the live ones.
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(slug)
            .cloned())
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
    let response = list_my_rooms(axum::extract::State(state), session).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).expect("json body"))
}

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
            "currentItem": null,
            "viewerCount": 0,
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
                "currentItem": null,
                "viewerCount": 0,
            },
            {
                "roomId": "plain-room",
                "createdAt": 1000,
                "hasPassword": false,
                "defaultJoinRole": "guest",
                "permanent": true,
                "currentItem": null,
                "viewerCount": 0,
            },
        ])
    );
}

#[tokio::test]
async fn rows_carry_permanent() {
    use bakasync_ws::realtime::slugs::generate_random_slug;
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
async fn rows_carry_current_item_and_viewer_count() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    let mut state = create_room_state("queued-room", &uid, OwnerKind::User, 2000);
    state.playlist = vec![
        PlaylistItem {
            id: "first".to_owned(),
            name: "First video".to_owned(),
            source_kind: "remote".to_owned(),
            playback_mode: "direct".to_owned(),
            source_url: "https://cdn.example/first.mp4".to_owned(),
            playable_url: "https://cdn.example/first.mp4".to_owned(),
            ingest_status: "ready".to_owned(),
            extra: [("thumbnailUrl".to_owned(), json!("/api/thumbnails/abc123"))]
                .into_iter()
                .collect(),
        },
        PlaylistItem {
            id: "second".to_owned(),
            name: String::new(),
            source_kind: "remote".to_owned(),
            playback_mode: "direct".to_owned(),
            source_url: "https://cdn.example/second.mp4".to_owned(),
            playable_url: "https://cdn.example/second.mp4".to_owned(),
            ingest_status: "resolving".to_owned(),
            extra: Default::default(),
        },
    ];
    state.current_index = 1;
    for (user, role) in [("u-1", Role::Owner), ("u-2", Role::Guest)] {
        state
            .participants
            .insert(user.to_owned(), Participant::new(role, 2000));
    }
    backend.put_room(&state);
    backend.put_room(&create_room_state(
        "empty-room",
        &uid,
        OwnerKind::User,
        1000,
    ));
    let mut thumb = create_room_state("thumb-room", &uid, OwnerKind::User, 1500);
    thumb.playlist = vec![PlaylistItem {
        id: "only".to_owned(),
        name: "Titled".to_owned(),
        source_kind: "remote".to_owned(),
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/only.mp4".to_owned(),
        playable_url: "https://cdn.example/only.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        extra: [("thumbnailUrl".to_owned(), json!("/api/thumbnails/abc123"))]
            .into_iter()
            .collect(),
    }];
    backend.put_room(&thumb);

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
    // The untitled current item falls back to its URL; the empty room has
    // no current item and no viewers.
    assert_eq!(
        by_id("queued-room")["currentItem"],
        json!({"name": "https://cdn.example/second.mp4", "thumbnailUrl": null})
    );
    assert_eq!(by_id("queued-room")["viewerCount"], json!(2));
    assert_eq!(
        by_id("thumb-room")["currentItem"],
        json!({"name": "Titled", "thumbnailUrl": "/api/thumbnails/abc123"})
    );
    assert_eq!(by_id("thumb-room")["viewerCount"], json!(0));
    assert_eq!(by_id("empty-room")["currentItem"], json!(null));
    assert_eq!(by_id("empty-room")["viewerCount"], json!(0));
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
