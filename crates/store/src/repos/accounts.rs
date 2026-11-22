//! Account repository: the durable account rows behind [`AccountRepo`].
//!
//! Implemented for [`SqlStore`](crate::sql::SqlStore), which is
//! what production wires. A Valkey [`Store`](crate::valkey::Store)
//! impl remains for the WS no-metadata fallback
//! (the WS `account_profile` lookup); the in-process `KevyStore` test
//! backend implements the same trait over
//! the account helpers
//! ([`register_account`](bakasync_domain::accounts::register_account),
//! [`find_account_by_name`](bakasync_domain::accounts::find_account_by_name)).

use crate::valkey::keys::user_sessions;
use crate::valkey::{Store, keys};
use bakasync_domain::accounts::{
    AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, SITE_ROLE_USER, StoredAccount,
    find_account_by_name, register_account,
};

/// Atomic name-claim script: `EXISTS` the name key (taken) and the user
/// row (uid collision), then `SET` the name, `HSET` the row, `SADD` the
/// identities entry and the `user:index` uid. Returns 1 (created), 0
/// (name taken), or -1 (uid collision). Canonical home of the script
/// previously shared through `bakasync_domain::accounts`.
#[doc(hidden)]
pub const CLAIM_ACCOUNT_SCRIPT: &str = r#"if redis.call("EXISTS", KEYS[1]) == 1 then return 0 end
if redis.call("EXISTS", KEYS[2]) == 1 then return -1 end
redis.call("SET", KEYS[1], ARGV[1])
redis.call("HSET", KEYS[2], "username", ARGV[2], "password_hash", ARGV[3], "site_role", ARGV[4], "disabled", "false", "created_at", ARGV[5])
redis.call("SADD", KEYS[3], "local")
redis.call("SADD", KEYS[4], ARGV[1])
return 1"#;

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

impl AccountRepo for Store {
    type Error = crate::valkey::StoreError;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        register_account(self, username, password_hash).await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        find_account_by_name(self, username).await
    }

    async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        AccountStore::load_account(self, uid).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        // Same write as the admin backend: one `HSET`, no TTL.
        self.hset(
            &keys::user(uid),
            "disabled",
            if disabled { "true" } else { "false" },
        )
        .await
    }

    async fn password_hash(&self, uid: &str) -> Result<Option<String>, Self::Error> {
        Ok(AccountStore::load_account(self, uid)
            .await?
            .map(|row| row.password_hash))
    }

    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        // Same write as the password endpoint: one `HSET`, no TTL.
        self.hset(&keys::user(uid), "password_hash", hash).await
    }

    async fn set_display_name(
        &self,
        uid: &str,
        display_name: Option<&str>,
    ) -> Result<(), Self::Error> {
        // Empty clears: store "" so absent and cleared read back as None.
        self.hset(&keys::user(uid), "displayName", display_name.unwrap_or(""))
            .await
    }

    async fn delete_account(&self, uid: &str) -> Result<bool, Self::Error> {
        const CLEANUP: &str = r#"local oidc = redis.call("SMEMBERS", KEYS[4])
for _, m in ipairs(oidc) do redis.call("DEL", m) end
redis.call("DEL", KEYS[2])
redis.call("DEL", KEYS[3])
redis.call("DEL", KEYS[4])
redis.call("DEL", KEYS[5])
redis.call("DEL", KEYS[7])
redis.call("SREM", KEYS[6], ARGV[2])
redis.call("DEL", KEYS[1])
return 1"#;
        let Some(row) = AccountStore::load_account(self, uid).await? else {
            return Ok(false);
        };
        let user_key = keys::user(uid);
        let name_key = keys::user_name(&row.username);
        let ids_key = keys::user_identities(uid);
        let oidc_key = keys::user_oidc_index(uid);
        let sessions_key = user_sessions(uid);
        let rooms_key = keys::user_rooms(uid);
        let _: i64 = self
            .eval(
                CLEANUP,
                &[
                    user_key.as_str(),
                    name_key.as_str(),
                    ids_key.as_str(),
                    oidc_key.as_str(),
                    sessions_key.as_str(),
                    keys::user_index(),
                    rooms_key.as_str(),
                ],
                &[uid, uid],
            )
            .await?;
        Ok(true)
    }
}

impl AccountStore for Store {
    type Error = crate::valkey::StoreError;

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
        let key = crate::valkey::keys::user(uid);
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
