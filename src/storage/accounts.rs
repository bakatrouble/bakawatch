//! Account repository: the `user:{uid}` rows behind [`AccountRepo`].
//!
//! The Valkey implementation wraps the existing account helpers
//! ([`register_account`](crate::auth::accounts::register_account),
//! [`find_account_by_name`](crate::auth::accounts::find_account_by_name),
//! [`AccountStore::load_account`](crate::auth::accounts::AccountStore))
//! and the same single-field `HSET`s the admin and password endpoints use
//! today. No Lua script is moved or rewritten here.

use crate::auth::accounts::{
    AccountStore, RegisterOutcome, StoredAccount, find_account_by_name, register_account,
};
use crate::store::{Store, keys};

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
}

impl AccountRepo for Store {
    type Error = crate::store::StoreError;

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
}
