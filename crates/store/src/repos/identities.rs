//! OIDC identity rows: the `(provider, subject)` links and the atomic claim.
//! The find-or-create flow lives here too.
//!
//! [`SqlStore`](crate::sql::SqlStore) holds the SQL; the
//! [`IdentitiesRepo`](crate::repos::IdentitiesRepo) repo forwards to it. The
//! find-or-create flow and its username rules live here too: they only
//! orchestrate the claim methods above.

use bakawatch_schema::account::AccountView;

use super::accounts::{StoredAccount, account_keys, new_uid, utc_now_secs};
use crate::sql::{SqlStore, SqlStoreError};

/// Provider label used in `user:identity:{provider}:{sub}`.
pub const OIDC_PROVIDER: &str = "oidc";
/// Identities SET member recorded for an OIDC link.
pub const OIDC_IDENTITY_MEMBER: &str = "oidc";

/// Minimum username length (3–32 chars).
pub const USERNAME_MIN_LEN: usize = 3;
/// Maximum username length (3–32 chars).
pub const USERNAME_MAX_LEN: usize = 32;

/// Inputs for one atomic OIDC account claim
/// ([`SqlStore::claim_oidc_account`](crate::sql::SqlStore)).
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

/// Outcome of linking an identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    AlreadyLinked,
    Conflict,
}

/// Outcome of unlinking an identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlinkOutcome {
    Removed,
    NoLink,
}

/// Keep only username characters, capped at 32 chars (char-boundary
/// safe).
fn sanitize_candidate(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.' || *c == '-')
        .take(USERNAME_MAX_LEN)
        .collect()
}

/// Derive the first-choice username for a new OIDC account: the sanitized
/// `preferred_username` when it fits the username charset, else `oidc-{sub}` (sanitized and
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
#[must_use]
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
        /// The linked account.
        account: AccountView,
    },
    /// A new OIDC-only account (empty password hash) was created and linked.
    Created {
        /// The new account.
        account: AccountView,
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
pub async fn find_or_create_account(
    store: &SqlStore,
    preferred_username: Option<&str>,
    sub: &str,
) -> Result<FindOrCreateOutcome, FindOrCreateError<SqlStoreError>> {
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
        return Ok(FindOrCreateOutcome::Found {
            account: account.into_view(),
        });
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
                return Ok(FindOrCreateOutcome::Created {
                    account: account.into_view(),
                });
            }
            ClaimOidcOutcome::NameTaken | ClaimOidcOutcome::UidCollision => {}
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
                return Ok(FindOrCreateOutcome::Found {
                    account: account.into_view(),
                });
            }
        }
    }
    Err(FindOrCreateError::UsernameExhausted)
}

/// OIDC identity repo, durable in SQL.
#[derive(Clone, Debug)]
pub struct IdentitiesRepo {
    pub(crate) sql: SqlStore,
}

impl IdentitiesRepo {
    /// Find the account linked to `(provider, sub)` or create it. See
    /// [`find_or_create_account`](crate::repos::identities::find_or_create_account).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_or_create_account(
        &self,
        preferred_username: Option<&str>,
        sub: &str,
    ) -> Result<
        crate::repos::identities::FindOrCreateOutcome,
        crate::repos::identities::FindOrCreateError<SqlStoreError>,
    > {
        crate::repos::identities::find_or_create_account(&self.sql, preferred_username, sub).await
    }

    /// The uid linked to `(provider, sub)`, if any.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, SqlStoreError> {
        self.sql.lookup_identity(provider, sub).await
    }

    /// The provider names linked to `uid`, sorted.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn load_identities(&self, uid: &str) -> Result<Vec<String>, SqlStoreError> {
        self.sql.load_identities(uid).await
    }

    /// Read the account by uid (the OIDC find-or-create flow).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn load_account(&self, uid: &str) -> Result<Option<AccountView>, SqlStoreError> {
        Ok(self
            .sql
            .load_account(uid)
            .await?
            .map(StoredAccount::into_view))
    }

    /// Claim a name, uid, and identity for a new OIDC account atomically.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> Result<ClaimOidcOutcome, SqlStoreError> {
        self.sql.claim_oidc_account(new).await
    }

    /// Attach `(provider, sub)` to `uid`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, SqlStoreError> {
        self.sql.link_identity(provider, sub, uid).await
    }

    /// Detach `provider` from `uid`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<UnlinkOutcome, SqlStoreError> {
        self.sql.unlink_identity(provider, uid).await
    }
}
