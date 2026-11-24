//! Session login rules: the logged-in uid marker plus the test session.
//!
//! The cookie layer and the Valkey session store live in `bakawatch-api`
//! (`session` module); this module holds only the login procedures that
//! the HTTP handlers and the tests share.

pub mod accounts;
pub mod store;

// Only `test_session` (gated below) needs `Arc` and `SessionStore`.
#[cfg(any(test, feature = "test-helpers"))]
use std::sync::Arc;
#[cfg(any(test, feature = "test-helpers"))]
use tower_sessions::SessionStore;

use tower_sessions::Session;

/// Session key in the login payload: the logged-in account uid.
/// Sliding session lifetime in days (~30 days).
pub const SESSION_TTL_DAYS: i64 = 30;

pub const SESSION_USER_KEY: &str = "uid";

/// Session type used in tests: any [`SessionStore`] works with [`Session`].
/// Behind the `test-helpers` feature so release builds never
/// contain it: integration tests enable the feature via dev-dependencies.
#[cfg(any(test, feature = "test-helpers"))]
pub fn test_session<S: SessionStore>(store: S) -> Session {
    Session::new(None, Arc::new(store), None)
}

/// Record the logged-in uid in the session (called after register/login).
/// The session id is cycled first so a pre-login id cannot be reused.
pub async fn login_session(
    session: &Session,
    uid: &str,
) -> Result<(), tower_sessions::session::Error> {
    session.cycle_id().await?;
    session.insert(SESSION_USER_KEY, uid).await?;
    Ok(())
}

/// The logged-in uid, or `None` for anonymous requests.
pub async fn session_user(session: &Session) -> Option<String> {
    session.get::<String>(SESSION_USER_KEY).await.ok().flatten()
}

/// Destroy the session: the record is removed from the store and the cookie
/// is cleared on the response.
pub async fn destroy_session(session: &Session) -> Result<(), tower_sessions::session::Error> {
    session.delete().await
}
