//! `DELETE /api/rooms/{id}`: room deletion (`PLAN.md` §2.10, T25).
//!
//! Body `{confirm: "<slug>", userId?, userSecret?}`: `confirm` must equal
//! the room slug exactly. The caller is the owner — the session account, or
//! the anonymous `userId + userSecret` pair (T06) for anonymous-owned rooms —
//! or a site admin. Wrong confirm is `400 confirm_mismatch`, neither owner
//! nor admin is `403 forbidden`, unknown room is `404 room_not_found`, and
//! success is `204` with no body. Admin deletions of someone else's room
//! write to `audit:admin` (see [`crate::realtime::delete`]).

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../tests/support/kevy_store.rs"]
mod kevy_store;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::delete,
};
use serde::Deserialize;
use serde_json::json;
use tower_sessions::Session;

use crate::auth::accounts::AccountStore;
use crate::auth::caller;
use crate::realtime::admission::Caller;
use crate::realtime::delete::{self, DeleteError};
use crate::realtime::delete_store::DeleteStore;
use crate::realtime::dispatch::s2c::room_deleted_event;
use crate::store::Store;
use crate::ws::{FanoutEvent, WsState};

/// `DELETE /api/rooms/{id}` JSON body. Anonymous owners pass their
/// browser-kept pair; logged-in callers only need `confirm`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRequest {
    /// Must equal the room slug exactly.
    pub confirm: String,
    /// Anonymous owner id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous owner secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}

/// Shared handler state: the room backend plus the account backend.
#[derive(Debug, Clone)]
pub struct RoomsState<S = Store, A = Store> {
    /// Room keys backend (Valkey in prod, fake in tests).
    pub rooms: S,
    /// Account backend for the session → caller mapping.
    pub accounts: A,
    /// Live socket handles (fan-out + registry). `None` in unit tests and
    /// in servers started without WS state: deletion still removes the room
    /// but no socket is notified. Production always sets this (see
    /// `main.rs`), so connected sockets receive `room:deleted` and close
    /// (PLAN §2.10) no matter which surface deleted the room.
    pub ws: Option<WsState>,
}

impl<S, A> RoomsState<S, A> {
    /// Build handler state from a room backend and an account backend.
    pub fn new(rooms: S, accounts: A) -> Self {
        Self {
            rooms,
            accounts,
            ws: None,
        }
    }

    /// Attach the live socket handles so deletion notifies member sockets.
    pub fn with_ws(mut self, ws: WsState) -> Self {
        self.ws = Some(ws);
        self
    }
}

fn err(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({ "error": code }))).into_response()
}

/// `DELETE /api/rooms/{id}`. Auth (403) is checked before confirm (400):
/// a non-owner always gets 403 regardless of the confirm value.
#[utoipa::path(
    delete,
    path = "/api/rooms/{id}",
    params(("id" = String, Path, description = "Room slug")),
    request_body = DeleteRequest,
    responses(
        (status = 204, description = "Room deleted"),
        (status = 400, description = "Confirm does not match the slug", body = serde_json::Value),
        (status = 403, description = "Neither owner nor admin", body = serde_json::Value),
        (status = 404, description = "Unknown room", body = serde_json::Value),
        (status = 500, description = "Store failure", body = serde_json::Value)
    )
)]
pub async fn delete_room_handler<S, A>(
    State(state): State<RoomsState<S, A>>,
    session: Session,
    Path(room_id): Path<String>,
    Json(body): Json<DeleteRequest>,
) -> Response
where
    S: DeleteStore + Clone + Send + Sync + 'static,
    A: AccountStore + Clone + Send + Sync + 'static,
{
    let saved = match state.rooms.load_state(&room_id).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return err(StatusCode::NOT_FOUND, "room_not_found"),
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let account = match caller::session_account(&state.accounts, &session).await {
        Ok(account) => account,
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let actor: Caller = match account {
        Some(row) => caller::account_caller(&row),
        None => match (&body.user_id, &body.user_secret) {
            (Some(id), Some(secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.clone(),
                    user_secret: secret.clone(),
                }
            }
            _ => return err(StatusCode::FORBIDDEN, "forbidden"),
        },
    };
    let owner = match delete::check_owner(&state.rooms, &saved, &actor).await {
        Ok(owner) => owner,
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    if !owner && !delete::is_site_admin(&actor) {
        return err(StatusCode::FORBIDDEN, "forbidden");
    }
    if !delete::confirm_matches(&saved, &body.confirm) {
        return err(StatusCode::BAD_REQUEST, "confirm_mismatch");
    }
    match delete::delete_room(&state.rooms, &room_id, &actor).await {
        Ok(_) => {
            // Same fan-out as the WS `room:delete` path: member sockets get
            // `room:deleted` and the transport closes them.
            if let Some(ws) = &state.ws {
                ws.fanout()
                    .publish(FanoutEvent::room(&room_id, room_deleted_event(&room_id)));
                ws.registry().remove_room(&room_id).await;
            }
            StatusCode::NO_CONTENT.into_response()
        }
        Err(DeleteError::NotFound) => err(StatusCode::NOT_FOUND, "room_not_found"),
        Err(DeleteError::Forbidden) => err(StatusCode::FORBIDDEN, "forbidden"),
        Err(DeleteError::Store(_)) => err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

/// Route for `DELETE /api/rooms/{id}`. Mounted under the session layer.
pub fn router<S, A>(state: RoomsState<S, A>) -> Router
where
    S: DeleteStore + Clone + Send + Sync + 'static,
    A: AccountStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/rooms/{id}", delete(delete_room_handler::<S, A>))
        .with_state(state)
}

#[cfg(test)]
mod tests {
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
}
