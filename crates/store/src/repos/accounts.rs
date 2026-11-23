//! Account rows and their seams: the `user:{uid}` row, the atomic name
//! claim, the row types, and the helpers the repo forwards to.
//!
//! The claim is one atomic script (`SET` the name key, `HSET` the row,
//! `SADD` the identities set and the `user:index` member), so the first
//! claim wins and a duplicate — including a case variation — is rejected.
//! Key strings come from [`keys`], so scripts, SQL impls, and tests share
//! one layout.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng as _;

use crate::sql::{SqlStore, SqlStoreError};
use crate::valkey::keys;

/// Site role assigned to every account created here (the admin role is set
/// by the CLI or an admin, never here).
pub const SITE_ROLE_USER: &str = "user";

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
    /// Site role: `user` or `admin`.
    pub site_role: String,
    /// Disabled accounts cannot log in (set by A07).
    pub disabled: bool,
    /// Unix seconds at creation, stored as a string.
    pub created_at: String,
}

/// Inputs for one atomic account claim ([`SqlStore::claim_account`](crate::sql::SqlStore)).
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

/// The three keys for one account: name claim, user row, identities set.
/// The name key is lowercased by [`keys::user_name`], so claims and lookups
/// stay case-insensitive.
#[must_use]
pub fn account_keys(username: &str, uid: &str) -> (String, String, String) {
    (
        keys::user_name(username),
        keys::user(uid),
        keys::user_identities(uid),
    )
}

/// Lowercase name from a `user:name:{lower}` claim key.
#[must_use]
pub fn lower_from_name_key(name_key: &str) -> String {
    match name_key.strip_prefix(keys::USER_NAME_PREFIX) {
        Some(lower) => lower.to_owned(),
        None => name_key.to_lowercase(),
    }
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
        .map_or_default(|d| d.as_secs().to_string())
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
/// (2^-128) uid collision. The username must already pass validation;
/// this only enforces uniqueness.
pub async fn register_account(
    store: &SqlStore,
    username: &str,
    password_hash: &str,
) -> Result<RegisterOutcome, SqlStoreError> {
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
            ClaimOutcome::UidCollision => {}
        }
    }
}

/// Find an account by username (case-insensitive): name key → uid → row.
/// Returns `None` for an unclaimed name or a dangling name key.
pub async fn find_account_by_name(
    store: &SqlStore,
    username: &str,
) -> Result<Option<StoredAccount>, SqlStoreError> {
    let Some(uid) = store.lookup_uid(&keys::user_name(username)).await? else {
        return Ok(None);
    };
    store.load_account(&uid).await
}
