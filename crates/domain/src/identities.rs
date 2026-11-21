//! OIDC identity rows and the login find-or-create flow.
//!
//! Moved from `bakasync::auth::{oidc_identity, oidc_link, oidc_flow, local}`
//! (SYNC-203 step 2): the provider/member constants, the OIDC claim
//! inputs/outcomes, the [`OidcStore`] / [`OidcLinkStore`] traits, the link
//! outcomes, the username rules, and [`find_or_create_account`]. Key strings
//! are built inline with the same formats as `storage::valkey::keys` so this
//! crate stays dependency-free of storage. The Valkey `impl`s and the
//! session-marker helpers stay in the monolith.

use super::accounts::{AccountStore, StoredAccount, account_keys, new_uid, utc_now_secs};

/// Provider label used in `user:identity:{provider}:{sub}`.
pub const OIDC_PROVIDER: &str = "oidc";
/// Identities SET member recorded for an OIDC link.
pub const OIDC_IDENTITY_MEMBER: &str = "oidc";

/// Minimum username length (`PLAN.md` §2.8: 3–32 chars).
pub const USERNAME_MIN_LEN: usize = 3;
/// Maximum username length (`PLAN.md` §2.8: 3–32 chars).
pub const USERNAME_MAX_LEN: usize = 32;

/// Inputs for one atomic OIDC account claim
/// ([`OidcStore::claim_oidc_account`]).
#[derive(Debug, Clone, Copy)]
pub struct NewOidcAccount<'a> {
    /// `user:name:{lowercase}` key (lowercased by the caller).
    pub name_key: &'a str,
    /// `user:{uid}` key.
    pub user_key: &'a str,
    /// `user:{uid}:identities` key.
    pub identities_key: &'a str,
    /// OIDC provider label ([`OIDC_PROVIDER`]).
    pub provider: &'a str,
    /// OIDC subject (`sub` claim).
    pub subject: &'a str,
    /// Fresh random uid.
    pub uid: &'a str,
    /// Username derived from the ID token claims.
    pub username: &'a str,
    /// Unix seconds at creation.
    pub created_at: &'a str,
}

/// Atomic OIDC account-claim script, shared by the Valkey store and the
/// in-process test backend: name wins (0), then uid collision
/// (-1), then a raced identity link (-2); otherwise the name, row,
/// identities entry, identity link, and `user:index` member are written
/// (1).
#[doc(hidden)]
pub const CLAIM_OIDC_SCRIPT: &str = r#"if redis.call("EXISTS", KEYS[1]) == 1 then return 0 end
if redis.call("EXISTS", KEYS[2]) == 1 then return -1 end
if redis.call("EXISTS", KEYS[4]) == 1 then return -2 end
redis.call("SET", KEYS[1], ARGV[1])
redis.call("HSET", KEYS[2], "username", ARGV[2], "password_hash", "", "site_role", "user", "disabled", "false", "created_at", ARGV[3])
redis.call("SADD", KEYS[3], ARGV[4])
redis.call("SET", KEYS[4], ARGV[1])
redis.call("SADD", KEYS[5], ARGV[1])
return 1"#;

/// Outcome of an atomic OIDC account claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimOidcOutcome {
    /// Name, user row, identity link, and identities entry were all written.
    Created,
    /// `user:name:{lowercase}` already exists; nothing was written.
    NameTaken,
    /// The fresh uid collided with an existing `user:{uid}` row; the caller
    /// retries with a new uid.
    UidCollision,
    /// `user:identity:{provider}:{sub}` already links elsewhere (a
    /// concurrent login won the race); the caller re-reads the link.
    IdentityTaken,
}

/// Backend for OIDC identity rows. Extends [`AccountStore`] so
/// handlers bound on one trait see one backend error type.
pub trait OidcStore: AccountStore {
    /// `user:identity:{provider}:{sub}` → uid, or `None` when never linked.
    fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> impl std::future::Future<Output = Result<Option<String>, Self::Error>> + Send;
    /// Atomically claim `name_key` for `uid`, create the user row with an
    /// empty password hash (OIDC-only, no password set), and link the
    /// identity. Returns [`ClaimOidcOutcome::NameTaken`] on a taken name,
    /// [`ClaimOidcOutcome::IdentityTaken`] on a raced link.
    fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> impl std::future::Future<Output = Result<ClaimOidcOutcome, Self::Error>> + Send;
    /// Members of `user:{uid}:identities` (login methods); empty when the
    /// row or set is absent.
    fn load_identities(
        &self,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<Vec<String>, Self::Error>> + Send;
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

/// Backend for OIDC link/unlink.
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

/// OIDC link script, run by the in-process test backend: 0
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

/// Index-driven unlink script, run by the in-process test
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

/// Keep only §2.8 username characters, capped at 32 chars (char-boundary
/// safe).
fn sanitize_candidate(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.' || *c == '-')
        .take(USERNAME_MAX_LEN)
        .collect()
}

/// Derive the first-choice username for a new OIDC account: the sanitized
/// `preferred_username` when it fits §2.8, else `oidc-{sub}` (sanitized and
/// capped), else the constant `oidc-user`. The caller appends `-2`, `-3`, …
/// on collision.
#[must_use]
pub fn derive_username(preferred_username: Option<&str>, sub: &str) -> String {
    let candidate = sanitize_candidate(preferred_username.unwrap_or(""));
    if candidate.chars().count() >= USERNAME_MIN_LEN {
        return candidate;
    }
    let sub_part: String = sanitize_candidate(sub)
        .chars()
        .take(USERNAME_MAX_LEN - "oidc-".len())
        .collect();
    if sub_part.chars().count() >= USERNAME_MIN_LEN {
        return format!("oidc-{sub_part}");
    }
    "oidc-user".to_owned()
}

/// Suffix a taken username: `alice` → `alice-2`, capped at 32 chars by
/// truncating the base first.
#[doc(hidden)]
pub fn suffixed(base: &str, n: u32) -> String {
    let suffix = format!("-{n}");
    let keep = USERNAME_MAX_LEN.saturating_sub(suffix.len());
    let truncated: String = base.chars().take(keep).collect();
    format!("{truncated}{suffix}")
}

/// Outcome of [`find_or_create_account`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindOrCreateOutcome {
    /// The `(provider, sub)` link already pointed at a live row.
    Found {
        /// The linked account row.
        account: StoredAccount,
    },
    /// A new OIDC-only account (empty password hash) was created and linked.
    Created {
        /// The new account row.
        account: StoredAccount,
    },
}

/// Why [`find_or_create_account`] failed without a backend error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindOrCreateError<E> {
    /// The backend failed (fail-closed).
    Store(E),
    /// Names stayed taken after retries (practically unreachable).
    UsernameExhausted,
    /// The store acknowledged a write but the row did not read back
    /// (failover or eviction between claim and read). Fail-closed like a
    /// store error; distinct so operators can tell it apart.
    RowMissing,
}

/// Find the account linked to `(provider, sub)` or create it: derive the
/// username from `preferred_username`/`sub`, claim it atomically, and append
/// `-2`, `-3`, … on collisions. A raced identity link re-reads the winner.
/// Never merges by email: the email claim is not even an input.
pub async fn find_or_create_account<S>(
    store: &S,
    preferred_username: Option<&str>,
    sub: &str,
) -> Result<FindOrCreateOutcome, FindOrCreateError<S::Error>>
where
    S: OidcStore,
{
    let linked: Option<StoredAccount> = match store
        .lookup_identity(OIDC_PROVIDER, sub)
        .await
        .map_err(FindOrCreateError::Store)?
    {
        Some(uid) => store
            .load_account(&uid)
            .await
            .map_err(FindOrCreateError::Store)?,
        None => None,
    };
    if let Some(account) = linked {
        return Ok(FindOrCreateOutcome::Found { account });
    }
    let created_at = utc_now_secs();
    let base = derive_username(preferred_username, sub);
    for attempt in 0..64u32 {
        let username = if attempt == 0 {
            base.clone()
        } else {
            suffixed(&base, attempt + 1)
        };
        let uid = new_uid();
        let (name_key, user_key, identities_key) = account_keys(&username, &uid);
        match store
            .claim_oidc_account(NewOidcAccount {
                name_key: &name_key,
                user_key: &user_key,
                identities_key: &identities_key,
                provider: OIDC_PROVIDER,
                subject: sub,
                uid: &uid,
                username: &username,
                created_at: &created_at,
            })
            .await
            .map_err(FindOrCreateError::Store)?
        {
            ClaimOidcOutcome::Created => {
                let account = store
                    .load_account(&uid)
                    .await
                    .map_err(FindOrCreateError::Store)?
                    .ok_or(FindOrCreateError::RowMissing)?;
                return Ok(FindOrCreateOutcome::Created { account });
            }
            ClaimOidcOutcome::NameTaken | ClaimOidcOutcome::UidCollision => continue,
            ClaimOidcOutcome::IdentityTaken => {
                let uid = store
                    .lookup_identity(OIDC_PROVIDER, sub)
                    .await
                    .map_err(FindOrCreateError::Store)?
                    .ok_or(FindOrCreateError::RowMissing)?;
                let account = store
                    .load_account(&uid)
                    .await
                    .map_err(FindOrCreateError::Store)?
                    .ok_or(FindOrCreateError::RowMissing)?;
                return Ok(FindOrCreateOutcome::Found { account });
            }
        }
    }
    Err(FindOrCreateError::UsernameExhausted)
}
