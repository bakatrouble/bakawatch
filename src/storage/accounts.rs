//! Account repository: the durable account rows behind [`AccountRepo`].
//!
//! Implemented for [`SqlStore`](crate::storage::sql::SqlStore), which is
//! what production wires. A Valkey [`Store`](crate::storage::valkey::Store)
//! impl remains for the WS no-metadata fallback
//! ([`WsState::account_profile`](crate::ws::WsState::account_profile));
//! the in-process `KevyStore` test backend implements the same trait over
//! the account helpers
//! ([`register_account`](crate::auth::accounts::register_account),
//! [`find_account_by_name`](crate::auth::accounts::find_account_by_name)).

use crate::auth::accounts::{
    AccountStore, RegisterOutcome, StoredAccount, find_account_by_name, register_account,
};
use crate::storage::valkey::{Store, keys};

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
    type Error = crate::storage::valkey::StoreError;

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
        let Some(row) = AccountStore::load_account(self, uid).await? else {
            return Ok(false);
        };
        // SYNC-186: no owner index (`user:{uid}:rooms` removed); only the
        // account rows, name, identities, OIDC reverse index, sessions, and
        // the user index entry go away.
        const CLEANUP: &str = r#"local oidc = redis.call("SMEMBERS", KEYS[4])
for _, m in ipairs(oidc) do redis.call("DEL", m) end
redis.call("DEL", KEYS[2])
redis.call("DEL", KEYS[3])
redis.call("DEL", KEYS[4])
redis.call("DEL", KEYS[5])
redis.call("SREM", KEYS[6], ARGV[2])
redis.call("DEL", KEYS[1])
return 1"#;
        let user_key = keys::user(uid);
        let name_key = keys::user_name(&row.username);
        let ids_key = keys::user_identities(uid);
        let oidc_key = keys::user_oidc_index(uid);
        let sessions_key = crate::auth::sessions::user_sessions_key(uid);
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
                ],
                &[uid, uid],
            )
            .await?;
        Ok(true)
    }
}
