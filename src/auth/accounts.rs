//! Account persistence: the `user:{uid}` HASH, `user:name:{lowercase}`
//! claim, and `user:{uid}:identities` SET (`PLAN.md` §4).
//!
//! The name claim is one atomic Lua step (`SET` name key + `HSET` the user
//! row + `SADD` the identities set + `SADD` the `user:index` uid set), so
//! the first claim wins and a duplicate — including a case variation — is
//! rejected. [`Store`] is used through its existing helpers only
//! ([`Store::eval`], [`Store::get`], [`Store::hget`]);
//! nothing in `src/storage/valkey` is re-implemented here.

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../tests/support/kevy_store.rs"]
mod kevy_store;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng as _;

use crate::storage::valkey::{Store, keys};

/// Site role assigned to every account created here (`PLAN.md` §2.10:
/// the admin role is set by the CLI or an admin, never here).
pub const SITE_ROLE_USER: &str = "user";
/// Login method recorded in `user:{uid}:identities` for password accounts.
pub const IDENTITY_LOCAL: &str = "local";

/// Atomic name-claim script, shared by [`Store`] and the in-process
/// `KevyStore` test backend: `EXISTS` the name key (taken) and the user
/// row (uid collision), then `SET` the name, `HSET` the row, `SADD` the
/// identities entry and the `user:index` uid. Returns 1 (created), 0
/// (name taken), or -1 (uid collision).
#[doc(hidden)]
pub const CLAIM_ACCOUNT_SCRIPT: &str = r#"if redis.call("EXISTS", KEYS[1]) == 1 then return 0 end
if redis.call("EXISTS", KEYS[2]) == 1 then return -1 end
redis.call("SET", KEYS[1], ARGV[1])
redis.call("HSET", KEYS[2], "username", ARGV[2], "password_hash", ARGV[3], "site_role", ARGV[4], "disabled", "false", "created_at", ARGV[5])
redis.call("SADD", KEYS[3], "local")
redis.call("SADD", KEYS[4], ARGV[1])
return 1"#;

/// One account row: the `user:{uid}` HASH fields plus its uid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredAccount {
    /// Random id; the `user:{uid}` key suffix.
    pub uid: String,
    /// Username as originally registered (case preserved for display).
    pub username: String,
    /// Optional display name (`displayName` field, null when unset).
    pub display_name: Option<String>,
    /// argon2id PHC string; empty for OIDC-only users (no password set).
    pub password_hash: String,
    /// Site role: `user` or `admin` (`PLAN.md` §2.10).
    pub site_role: String,
    /// Disabled accounts cannot log in (`PLAN.md` §2.10; set by A07).
    pub disabled: bool,
    /// Unix seconds at creation, stored as a string.
    pub created_at: String,
}

/// Inputs for one atomic account claim ([`AccountStore::claim_account`]).
#[derive(Debug, Clone, Copy)]
pub struct NewAccount<'a> {
    /// `user:name:{lowercase}` key (lowercased by the builder).
    pub name_key: &'a str,
    /// `user:{uid}` key.
    pub user_key: &'a str,
    /// `user:{uid}:identities` key.
    pub identities_key: &'a str,
    /// Fresh random uid.
    pub uid: &'a str,
    /// Username as typed (case preserved for display).
    pub username: &'a str,
    /// argon2id PHC string.
    pub password_hash: &'a str,
    /// Unix seconds at creation.
    pub created_at: &'a str,
}

/// Outcome of an atomic name claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimOutcome {
    /// The name key, user row, and identities entry were all written.
    Created,
    /// `user:name:{lowercase}` already exists; nothing was written.
    NameTaken,
    /// The fresh uid collided with an existing `user:{uid}` row
    /// (2^-128 per try); the caller retries with a new uid.
    UidCollision,
}

/// Valkey backend for account rows. Implemented for [`Store`]; tests use
/// the in-process test backend.
pub trait AccountStore: Sync {
    /// Backend error; any error fails the request (no silent fallback).
    /// `Send` because handlers hold the error across awaits, and handler
    /// futures must be `Send`.
    type Error: std::fmt::Debug + Send;
    /// Atomically claim `name_key` for `uid` and create the user row plus
    /// the identities entry. Returns [`ClaimOutcome::NameTaken`] when the
    /// name key already exists (including a case variation, since callers
    /// pass the lowercased [`crate::storage::valkey::keys::user_name`] key).
    fn claim_account(
        &self,
        new: NewAccount<'_>,
    ) -> impl std::future::Future<Output = Result<ClaimOutcome, Self::Error>> + Send;
    /// `user:name:{lowercase}` → uid, or `None` when never claimed.
    fn lookup_uid(
        &self,
        name_key: &str,
    ) -> impl std::future::Future<Output = Result<Option<String>, Self::Error>> + Send;
    /// Read the `user:{uid}` HASH; `None` when the row is absent.
    fn load_account(
        &self,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<Option<StoredAccount>, Self::Error>> + Send;
}

/// Account password writes plus the per-user session index. Implemented for
/// [`Store`] (Valkey); tests use the in-process test backend. Lives here
/// (not in [`crate::rest`]) because the storage layer implements it.
pub trait PasswordStore: AccountStore {
    /// Overwrite the `password_hash` field of `user:{uid}`.
    fn set_password_hash(
        &self,
        uid: &str,
        hash: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;
    /// Record `sid` as live for `uid` (`user:{uid}:sessions` SET).
    fn track_session(
        &self,
        uid: &str,
        sid: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;
    /// Live session ids tracked for `uid`.
    fn live_session_ids(
        &self,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<Vec<String>, Self::Error>> + Send;
    /// Drop `sid` from `uid`'s index; no-op when absent.
    fn forget_session(
        &self,
        uid: &str,
        sid: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;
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

/// The three keys for one account: name claim, user row, identities set.
/// The name key is lowercased via the builder, so claims and lookups stay
/// case-insensitive per §2.8.
pub fn account_keys(username: &str, uid: &str) -> (String, String, String) {
    (
        crate::storage::valkey::keys::user_name(username),
        crate::storage::valkey::keys::user(uid),
        crate::storage::valkey::keys::user_identities(uid),
    )
}

/// Fresh account id: 128 random bits, base64url without padding (22 chars).
#[must_use]
pub fn new_uid() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Current Unix time in seconds, as stored in `created_at`.
#[must_use]
pub fn utc_now_secs() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_default()
}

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

/// Outcome of [`register_account`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterOutcome {
    /// Account created; carries the new uid.
    Created {
        /// The claimed uid (also stored under `user:name:{lowercase}`).
        uid: String,
    },
    /// The (case-insensitive) username is already taken.
    NameTaken,
}

/// Claim `username` for a new account, retrying with a fresh uid on the
/// (2^-128) uid collision. The username must already pass
/// [`crate::auth::local::validate_username`]; this only enforces uniqueness.
pub async fn register_account<S: AccountStore>(
    store: &S,
    username: &str,
    password_hash: &str,
) -> Result<RegisterOutcome, S::Error> {
    let created_at = utc_now_secs();
    loop {
        let uid = new_uid();
        let (name_key, user_key, identities_key) = account_keys(username, &uid);
        match store
            .claim_account(NewAccount {
                name_key: &name_key,
                user_key: &user_key,
                identities_key: &identities_key,
                uid: &uid,
                username,
                password_hash,
                created_at: &created_at,
            })
            .await?
        {
            ClaimOutcome::Created => return Ok(RegisterOutcome::Created { uid }),
            ClaimOutcome::NameTaken => return Ok(RegisterOutcome::NameTaken),
            ClaimOutcome::UidCollision => continue,
        }
    }
}

/// Find an account by username (case-insensitive): name key → uid → row.
/// Returns `None` for an unclaimed name or a dangling name key.
pub async fn find_account_by_name<S: AccountStore>(
    store: &S,
    username: &str,
) -> Result<Option<StoredAccount>, S::Error> {
    let Some(uid) = store
        .lookup_uid(&crate::storage::valkey::keys::user_name(username))
        .await?
    else {
        return Ok(None);
    };
    store.load_account(&uid).await
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::kevy_store::KevyStore;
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
