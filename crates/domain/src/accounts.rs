//! Account rows: the `user:{uid}` record plus the claim/store traits.
//!
//! The row type, the atomic-claim inputs/outcomes, the [`AccountStore`] /
//! [`PasswordStore`] traits, the site role, and the pure account helpers
//! (`account_keys`, `new_uid`, `utc_now_secs`, `register_account`,
//! `find_account_by_name`). All key strings are built inline with the same
//! formats as `bakasync_store::valkey::keys` so this crate stays
//! dependency-free of storage. The Valkey `impl`s live in `bakasync-store`;
//! the REST routes use these domain traits.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng as _;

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

/// Backend for account rows.
pub trait AccountStore: Sync {
    /// Backend error; any error fails the request (no silent fallback).
    /// `Send` because handlers hold the error across awaits, and handler
    /// futures must be `Send`.
    type Error: std::fmt::Debug + Send;
    /// Atomically claim `name_key` for `uid` and create the user row plus
    /// the identities entry. Returns [`ClaimOutcome::NameTaken`] when the
    /// name key already exists (including a case variation, since callers
    /// pass the lowercased name key).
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

/// Account password writes plus the per-user session index.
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

/// The three keys for one account: name claim, user row, identities set.
/// The name key is lowercased here, so claims and lookups stay
/// case-insensitive. Formats match `bakasync_store::valkey::keys`.
#[must_use]
pub fn account_keys(username: &str, uid: &str) -> (String, String, String) {
    (
        format!("user:name:{}", username.to_lowercase()),
        format!("user:{uid}"),
        format!("user:{uid}:identities"),
    )
}

/// Lowercase name from a `user:name:{lower}` claim key.
#[must_use]
pub fn lower_from_name_key(name_key: &str) -> String {
    match name_key.strip_prefix("user:name:") {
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

/// `user:name:{lowercase}` key builder (case-insensitive).
/// Format matches `bakasync_store::valkey::keys::user_name`.
#[must_use]
pub fn user_name_key(name: &str) -> String {
    format!("user:name:{}", name.to_lowercase())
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
            ClaimOutcome::UidCollision => {}
        }
    }
}

/// Find an account by username (case-insensitive): name key → uid → row.
/// Returns `None` for an unclaimed name or a dangling name key.
pub async fn find_account_by_name<S: AccountStore>(
    store: &S,
    username: &str,
) -> Result<Option<StoredAccount>, S::Error> {
    let Some(uid) = store.lookup_uid(&user_name_key(username)).await? else {
        return Ok(None);
    };
    store.load_account(&uid).await
}

/// Durable account rows: create (case-insensitive unique), find by username
/// and by uid, disable, and read/write the password hash. Valkey-free: the
/// only backend type named is the associated [`Error`](Self::Error).
pub trait AccountRepo: Sync {
    /// Backend error; any error fails the request (no silent fallback).
    /// `Send` because handlers hold the error across awaits, and handler
    /// futures must be `Send`.
    type Error: std::fmt::Debug + Send;

    /// Claim `username` for a new account (first claim wins, including case
    /// variations) and create its row, retrying uid collisions internally.
    fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> impl std::future::Future<Output = Result<RegisterOutcome, Self::Error>> + Send;

    /// Find an account by username (case-insensitive); `None` when unclaimed
    /// or dangling.
    fn find_by_username(
        &self,
        username: &str,
    ) -> impl std::future::Future<Output = Result<Option<StoredAccount>, Self::Error>> + Send;

    /// Read the `user:{uid}` row; `None` when absent.
    fn find_by_uid(
        &self,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<Option<StoredAccount>, Self::Error>> + Send;

    /// Overwrite the `disabled` flag of `user:{uid}`.
    fn set_disabled(
        &self,
        uid: &str,
        disabled: bool,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;

    /// The stored argon2id PHC string; `None` when the row is absent.
    /// OIDC-only accounts store an empty hash.
    fn password_hash(
        &self,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<Option<String>, Self::Error>> + Send;

    /// Overwrite the `password_hash` field of `user:{uid}`.
    fn set_password_hash(
        &self,
        uid: &str,
        hash: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;

    /// Overwrite the `displayName` field of `user:{uid}` (`None` clears it).
    fn set_display_name(
        &self,
        uid: &str,
        display_name: Option<&str>,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;

    /// Remove the account row, name key, identities, OIDC links, and the
    /// uid index member. Returns `true` when a row was removed.
    fn delete_account(
        &self,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<bool, Self::Error>> + Send;
}
