//! Session cookie layer and the Valkey session store.
//!
//! The HTTP session mechanism: the `bakawatch_session` cookie plus the
//! [`store::ValkeySessionStore`] backing it. Auth procedures (login rules,
//! OIDC flows, caller resolution) live in `bakawatch-auth`; this module
//! holds only the HTTP/session wiring.
//!
//! The cookie carries the `tower-sessions` session id; the logged-in uid
//! marker inside the record is read by `bakawatch-auth`.

use tower_sessions::{Expiry, SessionManagerLayer, cookie::SameSite};

use bakawatch_auth::session::SESSION_TTL_DAYS;
use bakawatch_auth::session::store::ValkeySessionStore;
use bakawatch_store::Store;

/// Name of the session cookie.
pub const SESSION_COOKIE_NAME: &str = "bakawatch_session";
/// Whether the session cookie gets the `Secure` flag.
/// `Secure` is set whenever `PUBLIC_DOMAIN` points at production https:
/// either an explicit `https://` URL or a bare production domain. It stays
/// off when the domain is unset/empty (localhost dev) or explicitly
/// `http://`, so plain-http dev servers still receive the cookie.
#[must_use]
pub fn cookie_secure(public_domain: Option<&str>) -> bool {
    let Some(domain) = public_domain.map(str::trim).filter(|d| !d.is_empty()) else {
        return false;
    };
    match domain.split_once("://") {
        Some((scheme, _)) => scheme.eq_ignore_ascii_case("https"),
        // A bare domain names the production host (served over TLS).
        None => true,
    }
}

/// Build the session middleware layer: `HttpOnly`, `SameSite=Lax`,
/// `Secure` per [`cookie_secure`], sliding expiry of [`SESSION_TTL_DAYS`].
#[must_use]
pub fn session_layer(
    store: &Store,
    public_domain: Option<&str>,
) -> SessionManagerLayer<ValkeySessionStore> {
    SessionManagerLayer::new(ValkeySessionStore::new(store.clone()))
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(cookie_secure(public_domain))
        .with_expiry(Expiry::OnInactivity(time::Duration::days(SESSION_TTL_DAYS)))
}
