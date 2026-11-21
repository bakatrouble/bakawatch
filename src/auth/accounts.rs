//! Account persistence: the `user:{uid}` HASH, `user:name:{lowercase}`
//! claim, and `user:{uid}:identities` SET (`PLAN.md` §4).
//!
//! Moved to [`bakasync_domain::accounts`] (SYNC-203 step 2); this module
//! re-exports the row type, claim types, store traits, and helpers so
//! existing `crate::auth::accounts::*` paths keep working. The Valkey
//! `impl` for [`Store`] stays here.
//!
//! The name claim is one atomic Lua step (`SET` name key + `HSET` the user
//! row + `SADD` the identities set + `SADD` the `user:index` uid set), so
//! the first claim wins and a duplicate — including a case variation — is
//! rejected. [`Store`] is used through its existing helpers only
//! ([`Store::eval`], [`Store::get`], [`Store::hget`]);
//! nothing in `src/storage/valkey` is re-implemented here.

use crate::storage::valkey::{Store, keys};

pub use bakasync_domain::accounts::{
    AccountStore, CLAIM_ACCOUNT_SCRIPT, ClaimOutcome, NewAccount, PasswordStore, RegisterOutcome,
    SITE_ROLE_USER, StoredAccount, account_keys, find_account_by_name, lower_from_name_key,
    new_uid, register_account, user_name_key, utc_now_secs,
};

/// Maximum account display-name length in characters.
pub const MAX_ACCOUNT_DISPLAY_NAME_LEN: usize = 64;

/// Errors from account display-name validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountDisplayNameError {
    /// Trimmed name exceeds 64 characters.
    TooLong,
    /// Trimmed name contains control characters.
    InvalidCharacters,
}

/// Validate an account display name: trim, empty clears to `None`, else
/// at most 64 characters with no control characters.
pub fn validate_account_display_name(
    raw: Option<&str>,
) -> Result<Option<String>, AccountDisplayNameError> {
    let trimmed = raw.map(str::trim).filter(|s| !s.is_empty());
    let Some(name) = trimmed else {
        return Ok(None);
    };
    if name.chars().count() > MAX_ACCOUNT_DISPLAY_NAME_LEN {
        return Err(AccountDisplayNameError::TooLong);
    }
    if name.chars().any(|c| c.is_control()) {
        return Err(AccountDisplayNameError::InvalidCharacters);
    }
    Ok(Some(name.to_owned()))
}

/// Presence name for an account user: the display name when set (and
/// non-blank), else the username. The header menu and `presence:batch`
/// entries use this; telemetry still only sees the hashed user id.
pub fn presence_name<'a>(display_name: Option<&'a str>, username: &'a str) -> &'a str {
    display_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(username)
}

impl AccountStore for Store {
    type Error = crate::storage::valkey::StoreError;

    async fn claim_account(&self, new: NewAccount<'_>) -> Result<ClaimOutcome, Self::Error> {
        let n: i64 = self
            .eval(
                CLAIM_ACCOUNT_SCRIPT,
                &[
                    new.name_key,
                    new.user_key,
                    new.identities_key,
                    keys::user_index(),
                ],
                &[
                    new.uid,
                    new.username,
                    new.password_hash,
                    SITE_ROLE_USER,
                    new.created_at,
                ],
            )
            .await?;
        Ok(match n {
            1 => ClaimOutcome::Created,
            0 => ClaimOutcome::NameTaken,
            _ => ClaimOutcome::UidCollision,
        })
    }

    async fn lookup_uid(&self, name_key: &str) -> Result<Option<String>, Self::Error> {
        self.get(name_key).await
    }

    async fn load_account(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        let key = crate::storage::valkey::keys::user(uid);
        let username: Option<String> = self.hget(&key, "username").await?;
        let Some(username) = username else {
            return Ok(None);
        };
        let display_name: Option<String> = self.hget(&key, "displayName").await?;
        let password_hash: Option<String> = self.hget(&key, "password_hash").await?;
        let site_role: Option<String> = self.hget(&key, "site_role").await?;
        let disabled: Option<String> = self.hget(&key, "disabled").await?;
        let created_at: Option<String> = self.hget(&key, "created_at").await?;
        Ok(Some(StoredAccount {
            uid: uid.to_owned(),
            username,
            display_name: display_name.filter(|s| !s.is_empty()),
            password_hash: password_hash.unwrap_or_default(),
            site_role: site_role.unwrap_or_else(|| SITE_ROLE_USER.to_owned()),
            disabled: disabled.as_deref() == Some("true"),
            created_at: created_at.unwrap_or_default(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_support::KevyStore;
    #[tokio::test]
    async fn register_claims_name_once_case_insensitive() {
        let store = KevyStore::default();
        let first = register_account(&store, "Alice", "hash-1").await.unwrap();
        let uid = match first {
            RegisterOutcome::Created { uid } => uid,
            RegisterOutcome::NameTaken => panic!("first claim must succeed"),
        };
        assert!(!uid.is_empty());

        // Exact duplicate and case variations are all rejected.
        for dup in ["Alice", "ALICE", "alice", "aLiCe"] {
            assert_eq!(
                register_account(&store, dup, "hash-2").await.unwrap(),
                RegisterOutcome::NameTaken,
                "duplicate: {dup}"
            );
        }

        // The winner's row reads back; the username keeps its case.
        let found = find_account_by_name(&store, "aLiCe")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.uid, uid);
        assert_eq!(found.username, "Alice");
        assert_eq!(found.site_role, SITE_ROLE_USER);
        assert!(!found.disabled);
    }

    #[tokio::test]
    async fn unknown_name_finds_nothing() {
        let store = KevyStore::default();
        assert_eq!(find_account_by_name(&store, "nobody").await.unwrap(), None);
    }

    #[test]
    fn uid_is_22_char_base64url() {
        for _ in 0..16 {
            let uid = new_uid();
            assert_eq!(uid.len(), 22);
            assert!(
                uid.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            );
        }
        assert_ne!(new_uid(), new_uid());
    }
}
