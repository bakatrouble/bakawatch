//! `GET /api/me`: current user, site role, login methods, and room-creation
//! rights (`PLAN.md` §2.2).
//!
//! Identity comes from the session extractor in
//! [`crate::auth::sessions`] — the same session mechanism as the A01 auth
//! routes, no second session system. A disabled account (or a missing row)
//! is treated as anonymous. Store errors fail closed with `500`.
//!
//! Shape: `{user: null | {id, username, siteRole}, loginMethods,
//! canCreateRooms, canChooseSlug}`. Anonymous callers get `user: null`,
//! `canCreateRooms = ALLOW_ANONYMOUS`, `canChooseSlug = false`.
//! Logged-in callers get `canCreateRooms = canChooseSlug = true`.

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../tests/support/kevy_store.rs"]
mod kevy_store;
use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde::Serialize;
use serde_json::{Value, json};
use tower_sessions::Session;

use crate::auth::caller;
use crate::auth::oidc_identity::OidcStore;
use crate::config::ServeConfig;
use crate::store::Store;

/// The logged-in user block of the response.
#[derive(Debug, Serialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct MeUser {
    /// Account uid.
    pub id: String,
    /// Username as registered (case preserved).
    pub username: String,
    /// Site role (`user` or `admin`, §2.10).
    #[serde(rename = "siteRole")]
    pub site_role: String,
}

/// `GET /api/me` response body.
#[derive(Debug, Serialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct MeResponse {
    /// `None` for anonymous callers (including disabled accounts).
    pub user: Option<MeUser>,
    /// Login methods on the account (`["local"]`, `["oidc"]`, both, or
    /// `[]` for an OIDC-only user whose link predates the identities SET).
    #[serde(rename = "loginMethods")]
    pub login_methods: Vec<String>,
    /// `ALLOW_ANONYMOUS` for anonymous callers, `true` when logged in.
    #[serde(rename = "canCreateRooms")]
    pub can_create_rooms: bool,
    /// `false` for anonymous callers, `true` when logged in (§2.8).
    #[serde(rename = "canChooseSlug")]
    pub can_choose_slug: bool,
}

/// Config knobs this route reads (copied out of [`ServeConfig`]).
#[derive(Debug, Clone)]
pub struct MeConfig {
    /// `ALLOW_ANONYMOUS`: anonymous `canCreateRooms`.
    pub allow_anonymous: bool,
}

impl From<&ServeConfig> for MeConfig {
    fn from(cfg: &ServeConfig) -> Self {
        Self {
            allow_anonymous: cfg.allow_anonymous,
        }
    }
}

/// Shared handler state: the account backend plus config.
#[derive(Debug, Clone)]
pub struct MeState<S = Store> {
    /// Account rows (Valkey in prod, fake in tests).
    pub accounts: S,
    /// Copied from [`ServeConfig`] at startup.
    pub config: MeConfig,
}

impl<S> MeState<S> {
    /// Build handler state from a backend and config.
    pub fn new(accounts: S, config: MeConfig) -> Self {
        Self { accounts, config }
    }
}

/// `GET /api/me`. Always `200` except for a backend failure (`500`).
#[utoipa::path(
    get,
    path = "/api/me",
    responses(
        (status = 200, description = "Current user or anonymous rights", body = MeResponse),
        (status = 500, description = "Authentication backend unavailable")
    )
)]
pub async fn me<S>(State(state): State<MeState<S>>, session: Session) -> (StatusCode, Json<Value>)
where
    S: OidcStore + Clone + Send + Sync + 'static,
{
    let account = match caller::session_account(&state.accounts, &session).await {
        Ok(account) => account,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": "internal_error",
                    "message": "authentication backend unavailable",
                })),
            );
        }
    };
    let body = match account {
        Some(row) => {
            let identities = match state.accounts.load_identities(&row.uid).await {
                Ok(identities) => identities,
                Err(_) => {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({
                            "error": "internal_error",
                            "message": "authentication backend unavailable",
                        })),
                    );
                }
            };
            MeResponse {
                user: Some(MeUser {
                    id: row.uid.clone(),
                    username: row.username.clone(),
                    site_role: row.site_role.clone(),
                }),
                login_methods: caller::login_methods(&row, &identities),
                can_create_rooms: true,
                can_choose_slug: true,
            }
        }
        None => MeResponse {
            user: None,
            login_methods: Vec::new(),
            can_create_rooms: state.config.allow_anonymous,
            can_choose_slug: false,
        },
    };
    (
        StatusCode::OK,
        Json(serde_json::to_value(body).expect("MeResponse is JSON-serializable")),
    )
}

/// Route for `GET /api/me`. The caller wraps the merged app in the
/// [`session_layer`](crate::auth::sessions::session_layer) middleware.
pub fn router<S>(state: MeState<S>) -> Router
where
    S: OidcStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/me", get(me::<S>))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use tower_sessions::MemoryStore;

    use super::*;
    use crate::auth::accounts::{RegisterOutcome, register_account};
    use crate::routes::admin_store::AdminBackend;

    use crate::auth::sessions::{login_session, test_session};

    fn state(store: KevyStore, allow_anonymous: bool) -> MeState<KevyStore> {
        MeState::new(store, MeConfig { allow_anonymous })
    }

    async fn session_for(store: &KevyStore, username: &str, hash: &str) -> Session {
        let uid = match register_account(store, username, hash).await.unwrap() {
            RegisterOutcome::Created { uid } => uid,
            RegisterOutcome::NameTaken => panic!("fresh name taken"),
        };
        let session = test_session(MemoryStore::default());
        login_session(&session, &uid).await.unwrap();
        session
    }

    async fn body(
        store: KevyStore,
        allow_anonymous: bool,
        session: Session,
    ) -> (StatusCode, Value) {
        let (status, Json(body)) = me(State(state(store, allow_anonymous)), session).await;
        (status, body)
    }

    use super::kevy_store::KevyStore;
    #[tokio::test]
    async fn anonymous_inherits_allow_anonymous_true() {
        let session = test_session(MemoryStore::default());
        let (status, body) = body(KevyStore::default(), true, session).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["user"], Value::Null);
        assert_eq!(body["loginMethods"], json!([]));
        assert_eq!(body["canCreateRooms"], json!(true));
        assert_eq!(body["canChooseSlug"], json!(false));
    }

    #[tokio::test]
    async fn anonymous_forbidden_when_disallowed() {
        let session = test_session(MemoryStore::default());
        let (status, body) = body(KevyStore::default(), false, session).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["user"], Value::Null);
        assert_eq!(body["canCreateRooms"], json!(false));
        assert_eq!(body["canChooseSlug"], json!(false));
    }

    #[tokio::test]
    async fn logged_in_user_sees_identity_and_rights() {
        let store = KevyStore::default();
        let session = session_for(&store, "Alice", "argon2id-hash").await;
        for allow in [true, false] {
            let (status, body) = body(store.clone(), allow, session.clone()).await;
            assert_eq!(status, StatusCode::OK, "allow={allow}");
            assert_eq!(body["user"]["username"], json!("Alice"));
            assert_eq!(body["user"]["siteRole"], json!("user"));
            assert!(body["user"]["id"].as_str().is_some_and(|id| !id.is_empty()));
            assert_eq!(body["loginMethods"], json!(["local"]));
            assert_eq!(body["canCreateRooms"], json!(true));
            assert_eq!(body["canChooseSlug"], json!(true));
        }
    }

    #[tokio::test]
    async fn admin_site_role_flows_into_user_block() {
        let store = KevyStore::default();
        let session = session_for(&store, "Root", "argon2id-hash").await;
        let uid = caller::session_account(&store, &session)
            .await
            .unwrap()
            .unwrap()
            .uid;
        AdminBackend::set_site_role(&store, &uid, "admin")
            .await
            .unwrap();
        let (status, body) = body(store, true, session).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["user"]["siteRole"], json!("admin"));
    }

    #[tokio::test]
    async fn disabled_account_treated_as_anonymous() {
        let store = KevyStore::default();
        let session = session_for(&store, "Dave", "argon2id-hash").await;
        let uid = caller::session_account(&store, &session)
            .await
            .unwrap()
            .unwrap()
            .uid;
        AdminBackend::set_disabled(&store, &uid, true)
            .await
            .unwrap();
        let (status, body) = body(store, true, session).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["user"], Value::Null);
        assert_eq!(body["loginMethods"], json!([]));
        assert_eq!(body["canCreateRooms"], json!(true));
        assert_eq!(body["canChooseSlug"], json!(false));
    }

    #[tokio::test]
    async fn response_has_exact_shape() {
        let store = KevyStore::default();
        let session = session_for(&store, "Alice", "argon2id-hash").await;
        let (_, body) = body(store, true, session).await;
        let top: Vec<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            top,
            ["canChooseSlug", "canCreateRooms", "loginMethods", "user"]
        );
        let user: Vec<&str> = body["user"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(user, ["id", "siteRole", "username"]);
    }

    #[tokio::test]
    async fn get_me_through_router_anonymous() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt as _;
        use tower_sessions::{SessionManagerLayer, cookie::SameSite};

        use crate::auth::sessions::SESSION_COOKIE_NAME;

        let sessions = MemoryStore::default();
        let layer = SessionManagerLayer::new(sessions)
            .with_name(SESSION_COOKIE_NAME)
            .with_http_only(true)
            .with_same_site(SameSite::Lax)
            .with_secure(false);
        let app = router(state(KevyStore::default(), true)).layer(layer);
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/me")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["user"], Value::Null);
        assert_eq!(body["canCreateRooms"], json!(true));
    }
}
