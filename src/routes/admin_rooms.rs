//! `GET /api/admin/rooms`: admin-only room listing sorted by slug
//! (`PLAN.md` §2.2, §2.10). `total` counts every readable room; index ids
//! without a state are skipped with a warning. `createdAt` is
//! `ownerUpdatedAt` in unix millis.

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../tests/support/kevy_store.rs"]
mod kevy_store;
use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;
use serde_json::json;
use tower_sessions::SessionStore;

use super::admin::{ADMIN_LIST_MAX_LIMIT, AdminState, ListQuery, internal_error, require_admin};
use super::admin_store::AdminBackend;
use crate::realtime::state::OwnerKind;
use crate::storage::{AccountRepo, AuditLog};

/// One row of `GET /api/admin/rooms`: the room record projected to the list shape.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRoomRow {
    pub id: String,
    pub slug: String,
    #[serde(rename = "ownerId")]
    pub owner_id: String,
    /// Owner kind (`user` or `anonymous`). The enum lives in WS-owned
    /// `realtime::state` and carries no HTTP annotation, so the schema is
    /// written out here; it matches the lowercase wire values.
    /// @openapi { type: string, enum: [user, anonymous] }
    #[serde(rename = "ownerKind")]
    pub owner_kind: OwnerKind,
    #[serde(rename = "participantCount")]
    pub participant_count: usize,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}

/// `GET /api/admin/rooms` response body.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRoomsResponse {
    /// Room rows for the page, sorted by slug.
    pub rooms: Vec<AdminRoomRow>,
    /// Rows across all pages.
    pub total: usize,
}

/// `GET /api/admin/rooms`: paginated admin-only room list sorted by slug.
/// @route GET /api/admin/rooms
/// @scope http
/// @security sessionCookie
/// @query-param limit: u64 default=50 "Page size, clamped to 200"
/// @query-param offset: u64 default=0 "Rows to skip"
/// @return 200: $AdminRoomsResponse "Room rows with total"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 403: $ProblemBody application/problem+json "Admin role required"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn list_rooms<A, T>(
    State(state): State<AdminState<A, T>>,
    session: tower_sessions::Session,
    Query(query): Query<ListQuery>,
) -> Response
where
    A: AdminBackend + AccountRepo + AuditLog + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    if let Err(response) = require_admin(&state.backend, &session).await {
        return *response;
    }
    let mut states = match state.backend.list_room_states().await {
        Ok(states) => states,
        Err(_) => return internal_error(),
    };
    states.sort_by(|a, b| a.room_id.cmp(&b.room_id));
    let total = states.len();
    let limit = query.limit.min(ADMIN_LIST_MAX_LIMIT) as usize;
    let offset = (query.offset as usize).min(total);
    let end = offset.saturating_add(limit).min(total);
    let rooms: Vec<AdminRoomRow> = states[offset..end]
        .iter()
        .map(|saved| AdminRoomRow {
            id: saved.room_id.clone(),
            slug: saved.room_id.clone(),
            owner_id: saved.owner_id.clone(),
            owner_kind: saved.owner_kind,
            participant_count: saved.participants.len(),
            created_at: saved.owner_updated_at,
        })
        .collect();
    (
        StatusCode::OK,
        Json(json!({ "rooms": rooms, "total": total })),
    )
        .into_response()
}

/// Route for `GET /api/admin/rooms`, mounted under the session layer.
pub fn router<A, T>(state: AdminState<A, T>) -> Router
where
    A: AdminBackend + AccountRepo + AuditLog + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/admin/rooms", get(list_rooms::<A, T>))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, Mutex};

    use tower_sessions::MemoryStore;

    use super::*;
    use crate::auth::account_routes::PasswordStore;
    use crate::auth::accounts::{
        AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, StoredAccount, register_account,
    };

    use crate::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
    use crate::auth::sessions::{login_session, test_session};
    use crate::realtime::state::{Participant, Role, create_room_state};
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

        async fn find_by_username(
            &self,
            username: &str,
        ) -> Result<Option<StoredAccount>, Self::Error> {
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

        async fn list_audit(
            &self,
            _offset: usize,
            _limit: usize,
        ) -> Result<Vec<String>, Self::Error> {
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

    use super::kevy_store::KevyStore;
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
}
