//! `GET /api/me/rooms`: rooms owned by the logged-in account (`PLAN.md`
//! §2.2). Owned means the room state's `owner_id` equals the session
//! account id with `ownerKind == user`; anonymous-owned rooms are never
//! listed. Rows are sorted by `createdAt` descending, capped at 200.
//! Anonymous callers (no session, unknown uid, disabled account) get `401`
//! with the same `unauthenticated` shape as the admin routes.

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../tests/support/kevy_store.rs"]
mod kevy_store;
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;
use serde_json::json;
use tower_sessions::Session;

use super::admin::{err, internal_error};
use super::admin_store::AdminBackend;
use crate::auth::caller;
use crate::realtime::state::OwnerKind;
use crate::store::Store;

/// Maximum rows returned by `GET /api/me/rooms`.
pub const MY_ROOMS_MAX: usize = 200;

/// One row of `GET /api/me/rooms`: the owned room projected to the list
/// shape the web modal depends on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct MyRoomRow {
    /// Room slug.
    #[serde(rename = "roomId")]
    pub room_id: String,
    /// `ownerUpdatedAt` in unix millis.
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    /// Whether a join password is set.
    #[serde(rename = "hasPassword")]
    pub has_password: bool,
    /// Role newcomers join with (`guest` or `moderator`).
    #[serde(rename = "defaultJoinRole")]
    pub default_join_role: String,
}

/// `GET /api/me/rooms` response body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct MyRoomsResponse {
    /// Owned rooms, newest first, at most [`MY_ROOMS_MAX`].
    pub rooms: Vec<MyRoomRow>,
}

/// Shared handler state: the room backend (reads room states) plus the
/// account backend (maps the session to an account id).
#[derive(Debug, Clone)]
pub struct MyRoomsState<S = Store> {
    /// Room states and account rows (Valkey in prod, fake in tests).
    pub backend: S,
}

impl<S> MyRoomsState<S> {
    /// Build handler state from a backend.
    pub fn new(backend: S) -> Self {
        Self { backend }
    }
}

/// `GET /api/me/rooms`. `401` without a logged-in account, `500` on a
/// backend failure, else `200` with the owned rooms newest-first.
#[utoipa::path(
    get,
    path = "/api/me/rooms",
    responses(
        (status = 200, description = "Rooms owned by the logged-in account", body = MyRoomsResponse),
        (status = 401, description = "No session", body = serde_json::Value),
        (status = 500, description = "Authentication backend unavailable", body = serde_json::Value)
    )
)]
pub async fn list_my_rooms<S>(State(state): State<MyRoomsState<S>>, session: Session) -> Response
where
    S: AdminBackend + Clone + Send + Sync + 'static,
{
    let account = match caller::session_account(&state.backend, &session).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            return err(
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "authentication required",
            );
        }
        Err(_) => return internal_error(),
    };
    let states = match state.backend.list_owned_room_states(&account.uid).await {
        Ok(states) => states,
        Err(_) => return internal_error(),
    };
    // `list_owned_room_states` already returns only this account's
    // user-owned rooms; the filter re-asserts the contract below.
    let mut rows: Vec<MyRoomRow> = states
        .into_iter()
        .filter(|saved| saved.owner_kind == OwnerKind::User && saved.owner_id == account.uid)
        .map(|saved| MyRoomRow {
            room_id: saved.room_id.clone(),
            created_at: saved.owner_updated_at,
            has_password: saved.room_security.join_password_hash.is_some(),
            default_join_role: serde_json::to_value(saved.room_security.default_join_role)
                .expect("Role serializes to a string")
                .as_str()
                .unwrap_or("guest")
                .to_owned(),
        })
        .collect();
    rows.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.room_id.cmp(&b.room_id))
    });
    rows.truncate(MY_ROOMS_MAX);
    (StatusCode::OK, Json(json!({ "rooms": rows }))).into_response()
}

/// Route for `GET /api/me/rooms`, mounted under the session layer.
pub fn router<S>(state: MyRoomsState<S>) -> Router
where
    S: AdminBackend + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/me/rooms", get(list_my_rooms::<S>))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use tower_sessions::MemoryStore;

    use super::*;
    use crate::auth::accounts::{
        AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, StoredAccount, register_account,
    };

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
            }])
        );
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
}
