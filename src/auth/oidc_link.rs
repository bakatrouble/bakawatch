//! OIDC identity-link domain: session markers, link outcomes, and the
//! [`OidcLinkStore`] backend trait (implemented for SQL; the in-process
//! `KevyStore` test backend runs the same Lua). The HTTP handlers live in
//! [`crate::api::rest::oidc_link`].

use tower_sessions::{Session, session::Error as SessionError};

use super::oidc_identity::OidcStore;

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

/// Outcome of [`OidcLinkStore::link_identity`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    AlreadyLinked,
    Conflict,
}

/// Outcome of [`OidcLinkStore::unlink_identity`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlinkOutcome {
    Removed,
    NoLink,
}

/// Valkey backend for OIDC link/unlink, implemented for
/// [`SqlStore`](crate::storage::sql::SqlStore)
/// (single-row writes); the in-process test backend runs the same Lua.
pub trait OidcLinkStore: OidcStore {
    /// Attach `(provider, sub)` to `uid` (`Conflict` when taken by another uid).
    fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<LinkOutcome, Self::Error>> + Send;
    /// Remove the `(provider, *)` identity row pointing at `uid` (via the `user:{uid}:oidc` index).
    fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<UnlinkOutcome, Self::Error>> + Send;
}

/// OIDC link script, run by the in-process `KevyStore` test backend: 0
/// when the identity already points at `uid`, -1 on a cross-account
/// conflict, else the link plus both index entries (1).
#[doc(hidden)]
pub const LINK_IDENTITY_SCRIPT: &str = r#"local existing = redis.call("GET", KEYS[2])
if existing then
  if existing == ARGV[2] then return 0 end
  return -1
end
redis.call("SET", KEYS[2], ARGV[2])
redis.call("SADD", KEYS[1], ARGV[1])
redis.call("SADD", KEYS[3], KEYS[2])
return 1"#;

/// Index-driven unlink script, run by the in-process `KevyStore` test
/// backend: scans the caller's own `user:{uid}:oidc` set for this
/// provider's identity row pointing at `uid` (owner re-checked), and
/// drops the row plus both index entries.
#[doc(hidden)]
pub const UNLINK_IDENTITY_SCRIPT: &str = r#"local members = redis.call("SMEMBERS", KEYS[1])
for _, m in ipairs(members) do
  if string.sub(m, 1, string.len(ARGV[3])) == ARGV[3] then
    if redis.call("GET", m) == ARGV[2] then
      redis.call("DEL", m)
      redis.call("SREM", KEYS[1], m)
      redis.call("SREM", KEYS[2], ARGV[1])
      return 1
    end
  end
end
return 0"#;
