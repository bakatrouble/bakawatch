//! OIDC identity-link session markers. The HTTP handlers live in
//! [`crate::routes::rest::oidc_link`].

use tower_sessions::{Session, session::Error as SessionError};

/// Session key for the pending link target. Consumed one-time by the
/// callback, so a stale marker can never turn a later login into a link.
const SESSION_LINK_FOR_KEY: &str = "oidc_link_for";

/// Record `uid` as the link target for the pending PKCE flow.
pub async fn save_link_for(session: &Session, uid: &str) -> Result<(), SessionError> {
    session.insert(SESSION_LINK_FOR_KEY, uid).await
}

/// Take the link target out of the session (key removed either way).
pub async fn take_link_for(session: &Session) -> Option<String> {
    let uid: Option<String> = session.get(SESSION_LINK_FOR_KEY).await.ok()?;
    let _ = session.remove::<String>(SESSION_LINK_FOR_KEY).await;
    uid
}
