//! Account rows and their seams: the row type, the username normalization,
//! the registration flow, and the helpers the repo forwards to.
//!
//! The claim is one `INSERT` into `accounts`; the unique `username_lower`
//! index makes the first claim win and rejects a duplicate — including a
//! case variation. Callers pass the username as typed; [`username_lower`]
//! is the one place it is lowercased for storage and lookup.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng as _;

use bakawatch_schema::account::AccountView;

use crate::sql::{SqlStore, SqlStoreError};
use crate::valkey;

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

impl StoredAccount {
    /// Project the row into the cross-crate view: no password hash, just
    /// whether one is set.
    #[must_use]
    pub fn into_view(self) -> AccountView {
        AccountView {
            uid: self.uid,
            username: self.username,
            display_name: self.display_name,
            site_role: self.site_role,
            disabled: self.disabled,
            has_password: !self.password_hash.is_empty(),
            created_at: self.created_at,
        }
    }
}

/// Inputs for one account claim ([`SqlStore::claim_account`](crate::sql::SqlStore)).
#[derive(Debug, Clone, Copy)]
pub struct NewAccount<'a> {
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
    /// The case-insensitive username is already claimed; nothing was written.
    NameTaken,
    /// The fresh uid collided with an existing `user:{uid}` row
    /// (2^-128 per try); the caller retries with a new uid.
    UidCollision,
}

/// The stored `username_lower`: the username lowercased by Rust, used for
/// the case-insensitive claim and for lookups. Kept as its own column
/// because SQLite's `LOWER()` only folds ASCII.
#[must_use]
pub fn username_lower(username: &str) -> String {
    username.to_lowercase()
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
        /// The claimed uid.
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
        match store
            .claim_account(NewAccount {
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

/// Find an account by username (case-insensitive): `username_lower` → uid →
/// row. Returns `None` for an unclaimed name.
pub async fn find_account_by_name(
    store: &SqlStore,
    username: &str,
) -> Result<Option<StoredAccount>, SqlStoreError> {
    let Some(uid) = store.lookup_uid(username).await? else {
        return Ok(None);
    };
    store.load_account(&uid).await
}

/// Account repo: durable account rows in SQL, live sessions in Valkey.
#[derive(Clone, Debug)]
pub struct AccountsRepo {
    pub(crate) sql: SqlStore,
    pub(crate) cache: valkey::Store,
}

impl AccountsRepo {
    /// Claim `username` and create its row (first claim wins, case
    /// insensitive). See [`SqlStore::create_account`].
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, SqlStoreError> {
        self.sql.create_account(username, password_hash).await
    }

    /// Find an account by username (case-insensitive).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_by_username(
        &self,
        username: &str,
    ) -> Result<Option<AccountView>, SqlStoreError> {
        Ok(self
            .sql
            .find_by_username(username)
            .await?
            .map(StoredAccount::into_view))
    }

    /// Read the account row by uid.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_by_uid(&self, uid: &str) -> Result<Option<AccountView>, SqlStoreError> {
        Ok(self
            .sql
            .find_by_uid(uid)
            .await?
            .map(StoredAccount::into_view))
    }

    /// Overwrite the `disabled` flag.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), SqlStoreError> {
        self.sql.set_disabled(uid, disabled).await
    }

    /// The stored argon2id PHC string; `None` when the row is absent.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn password_hash(&self, uid: &str) -> Result<Option<String>, SqlStoreError> {
        self.sql.password_hash(uid).await
    }

    /// Overwrite the password hash.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), SqlStoreError> {
        self.sql.set_password_hash(uid, hash).await
    }

    /// Overwrite the display name (`None` clears it).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn set_display_name(
        &self,
        uid: &str,
        display_name: Option<&str>,
    ) -> Result<(), SqlStoreError> {
        self.sql.set_display_name(uid, display_name).await
    }

    /// Remove the account and its links. `true` when a row was removed.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn delete_account(&self, uid: &str) -> Result<bool, SqlStoreError> {
        self.sql.delete_account(uid).await
    }

    /// Record `sid` as live for `uid`.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn track_session(&self, uid: &str, sid: &str) -> Result<(), valkey::StoreError> {
        self.cache.session_index_add(uid, sid).await
    }

    /// Live session ids tracked for `uid`.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, valkey::StoreError> {
        self.cache.session_index_ids(uid).await
    }

    /// Drop `sid` from `uid`'s index; no-op when absent.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), valkey::StoreError> {
        self.cache.session_index_remove(uid, sid).await
    }
}
