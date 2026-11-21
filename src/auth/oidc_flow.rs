//! OIDC login flow helpers: config, one-time pending-login session state,
//! username derivation, and identity find-or-create (`PLAN.md` §2.2, §2.8).
//!
//! Moved to [`bakasync_domain::identities`] (SYNC-203 step 2); this module
//! re-exports [`derive_username`], [`find_or_create_account`], and the
//! outcome/error types so existing paths keep working. The network half
//! (discovery, token exchange, ID token verification) lives in
//! [`oidc_routes`](super::oidc_routes); the session round-trip and
//! [`OidcConfig`] stay here. No email claim is read anywhere: a login with
//! no linked `(provider, sub)` row creates a new account, never merges.
use tower_sessions::Session;

use crate::config::ServeConfig;

pub use bakasync_domain::identities::{
    FindOrCreateError, FindOrCreateOutcome, USERNAME_MAX_LEN, USERNAME_MIN_LEN, derive_username,
    find_or_create_account, suffixed,
};

/// Session key for the pending login's `state` secret.
const SESSION_STATE_KEY: &str = "oidc_state";
/// Session key for the pending login's `nonce` secret.
const SESSION_NONCE_KEY: &str = "oidc_nonce";
/// Session key for the pending login's PKCE verifier secret.
const SESSION_VERIFIER_KEY: &str = "oidc_verifier";

/// OIDC settings copied out of [`ServeConfig`] at startup. Enabled only when
/// all four `OIDC_*` values are set (same rule as
/// [`ServeConfig::oidc_enabled`]).
#[derive(Debug, Clone)]
pub struct OidcConfig {
    /// `OIDC_ISSUER` (also the discovery base URL).
    pub issuer: String,
    /// `OIDC_CLIENT_ID`.
    pub client_id: String,
    /// `OIDC_CLIENT_SECRET` (never logged).
    pub client_secret: String,
    /// `OIDC_REDIRECT_URL` (must route to the callback handler).
    pub redirect_url: String,
    /// `true` when all four values are non-empty.
    pub enabled: bool,
}

impl From<&ServeConfig> for OidcConfig {
    fn from(cfg: &ServeConfig) -> Self {
        let enabled = cfg.oidc_enabled();
        Self {
            issuer: cfg.oidc_issuer.clone().unwrap_or_default(),
            client_id: cfg.oidc_client_id.clone().unwrap_or_default(),
            client_secret: cfg.oidc_client_secret.clone().unwrap_or_default(),
            redirect_url: cfg.oidc_redirect_url.clone().unwrap_or_default(),
            enabled,
        }
    }
}

/// One pending login: secrets stored in the session by the login handler
/// and consumed once by the callback handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingLogin {
    /// `state` sent to the IdP; must match the callback's `state`.
    pub state: String,
    /// `nonce` sent with the authorize request; must match the ID token.
    pub nonce: String,
    /// PKCE verifier for the code exchange.
    pub pkce_verifier: String,
}

/// Store a pending login in the session. A session-store failure denies the
/// login (fail-closed).
pub async fn save_pending(
    session: &Session,
    pending: &PendingLogin,
) -> Result<(), tower_sessions::session::Error> {
    session.insert(SESSION_STATE_KEY, &pending.state).await?;
    session.insert(SESSION_NONCE_KEY, &pending.nonce).await?;
    session
        .insert(SESSION_VERIFIER_KEY, &pending.pkce_verifier)
        .await?;
    Ok(())
}

/// Take the pending login out of the session (one-time use: the keys are
/// removed whether or not all three are present). Returns `None` when the
/// session holds no complete pending login.
pub async fn take_pending(session: &Session) -> Option<PendingLogin> {
    let state: Option<String> = session.get(SESSION_STATE_KEY).await.ok()?;
    let nonce: Option<String> = session.get(SESSION_NONCE_KEY).await.ok()?;
    let pkce_verifier: Option<String> = session.get(SESSION_VERIFIER_KEY).await.ok()?;
    let _ = session.remove::<String>(SESSION_STATE_KEY).await;
    let _ = session.remove::<String>(SESSION_NONCE_KEY).await;
    let _ = session.remove::<String>(SESSION_VERIFIER_KEY).await;
    match (state, nonce, pkce_verifier) {
        (Some(state), Some(nonce), Some(pkce_verifier)) => Some(PendingLogin {
            state,
            nonce,
            pkce_verifier,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use tower_sessions::MemoryStore;

    use super::super::sessions::test_session;

    use super::*;

    use crate::test_support::KevyStore;
    #[test]
    fn username_prefers_preferred_username() {
        assert_eq!(derive_username(Some("Alice_99"), "sub"), "Alice_99");
        // Invalid chars are stripped, not rejected.
        assert_eq!(derive_username(Some("a b@c!"), "sub"), "abc");
        // Too short after sanitize: falls back to the sub.
        assert_eq!(derive_username(Some("a!"), "sub-123"), "oidc-sub-123");
        assert_eq!(derive_username(None, "sub-123"), "oidc-sub-123");
        // Empty sub: constant fallback (still §2.8-valid).
        assert_eq!(derive_username(None, ""), "oidc-user");
        assert_eq!(derive_username(Some(""), "!"), "oidc-user");
        // Capped at 32 chars.
        assert_eq!(derive_username(Some(&"a".repeat(40)), "s").len(), 32);
        // Suffixing caps the base so the total stays 32.
        assert_eq!(suffixed(&"a".repeat(32), 2).len(), 32);
        assert!(suffixed(&"a".repeat(32), 2).ends_with("-2"));
        assert_eq!(suffixed("alice", 2), "alice-2");
    }

    #[tokio::test]
    async fn pending_roundtrip_is_one_time() {
        let session = test_session(MemoryStore::default());
        assert_eq!(take_pending(&session).await, None);
        let pending = PendingLogin {
            state: "s".to_owned(),
            nonce: "n".to_owned(),
            pkce_verifier: "v".to_owned(),
        };
        save_pending(&session, &pending).await.unwrap();
        assert_eq!(take_pending(&session).await, Some(pending));
        assert_eq!(take_pending(&session).await, None);
    }

    #[tokio::test]
    async fn find_creates_then_finds_without_email() {
        let store = KevyStore::default();
        let created = find_or_create_account(&store, Some("Alice"), "sub-1")
            .await
            .unwrap();
        let uid = match created {
            FindOrCreateOutcome::Created { account } => {
                assert_eq!(account.username, "Alice");
                assert!(account.password_hash.is_empty());
                account.uid
            }
            FindOrCreateOutcome::Found { .. } => panic!("first login must create"),
        };
        // Same sub, different username hint: the link wins, no new account,
        // no email merge involved.
        let found = find_or_create_account(&store, Some("SomeoneElse"), "sub-1")
            .await
            .unwrap();
        match found {
            FindOrCreateOutcome::Found { account } => {
                assert_eq!(account.uid, uid);
                assert_eq!(account.username, "Alice");
            }
            FindOrCreateOutcome::Created { .. } => panic!("linked login must find"),
        }
    }

    #[tokio::test]
    async fn find_or_create_suffixes_taken_names() {
        let store = KevyStore::default();
        let first = find_or_create_account(&store, Some("Bob"), "sub-1")
            .await
            .unwrap();
        let second = find_or_create_account(&store, Some("Bob"), "sub-2")
            .await
            .unwrap();
        let (a, b) = match (first, second) {
            (
                FindOrCreateOutcome::Created { account: a },
                FindOrCreateOutcome::Created { account: b },
            ) => (a, b),
            _ => panic!("both logins must create"),
        };
        assert_eq!(a.username, "Bob");
        assert_eq!(b.username, "Bob-2");
        assert_ne!(a.uid, b.uid);
    }
}
