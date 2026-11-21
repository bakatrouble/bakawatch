//! OIDC identity-link domain: session markers, link outcomes, and the
//! [`OidcLinkStore`] backend trait (implemented for SQL; the in-process
//! `KevyStore` test backend runs the same Lua). The HTTP handlers live in
//! [`crate::routes::rest::oidc_link`].
//!
//! Moved to [`bakasync_domain::identities`] (SYNC-203 step 2); this module
//! re-exports [`LinkOutcome`], [`UnlinkOutcome`], [`OidcLinkStore`], and the
//! link scripts so existing paths keep working. The session-marker helpers
//! stay here.

use tower_sessions::{Session, session::Error as SessionError};

pub use bakasync_domain::identities::{LinkOutcome, OidcLinkStore, UnlinkOutcome};
pub use bakasync_store::identities::{LINK_IDENTITY_SCRIPT, UNLINK_IDENTITY_SCRIPT};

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
