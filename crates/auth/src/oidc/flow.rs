//! OIDC login flow helpers: config, one-time pending-login session state,
//! and username derivation.
use tower_sessions::Session;

use crate::config::AuthArgs;

/// Session key for the pending login's `state` secret.
const SESSION_STATE_KEY: &str = "oidc_state";
/// Session key for the pending login's `nonce` secret.
const SESSION_NONCE_KEY: &str = "oidc_nonce";
/// Session key for the pending login's PKCE verifier secret.
const SESSION_VERIFIER_KEY: &str = "oidc_verifier";

/// OIDC settings copied out of `AuthArgs` at startup. Enabled only when
/// all four `OIDC_*` values are set. `oidc_config` in `bakawatch-api` builds
/// this from the auth args; this struct carries only the copied values.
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

impl From<&AuthArgs> for OidcConfig {
    /// Build the OIDC config from the already-parsed auth args.
    ///
    /// The `From` impl would be foreign to `bakawatch-api`, so the orphan rule
    /// forbids it. Same seam pattern as `ws_config`.
    fn from(cfg: &AuthArgs) -> Self {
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
