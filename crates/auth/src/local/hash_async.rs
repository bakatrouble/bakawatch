//! Account password hashing and verification off-thread (argon2id). The
//! blocking pool keeps the CPU-bound work off the async workers; every verify
//! fails closed: a panicked or cancelled task is an error, never `Ok(true)`.
//! The parameters are the sync ones in [`crate::local`].

use thiserror::Error;

/// Hashing failure for account passwords. [`bakawatch_auth`] has no
/// error type of its own (its sync fns return `String`/`bool`), so the
/// async wrappers surface this one; HTTP callers map `Err` to `500`.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AccountArgonError {
    /// The argon2id hash or verify step failed.
    #[error("password hashing failed: {0}")]
    Hash(String),
    /// The blocking task panicked or was cancelled (fail closed).
    #[error("hashing task failed: {0}")]
    Blocking(String),
}

/// Shared `JoinError` message: carries no secret and no hash.
fn blocking_failed(error: &tokio::task::JoinError) -> String {
    format!("argon2 blocking task failed: {error}")
}

/// Map a failed blocking task to the account-password error.
fn account_join_error(error: &tokio::task::JoinError) -> AccountArgonError {
    AccountArgonError::Blocking(blocking_failed(error))
}

/// Run `f` on the blocking pool. `Err` only when the task panics or is
/// cancelled.
async fn blocking<F, T>(f: F) -> Result<T, tokio::task::JoinError>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f).await
}

/// Hash an account password off-thread. Same parameters as
/// [`crate::local::hash_password`]; `Err` only when hashing or the
/// blocking task fails.
pub async fn hash_account_password_async(password: &str) -> Result<String, AccountArgonError> {
    let owned = password.to_owned();
    blocking(move || {
        crate::local::hash_password(&owned)
            .map_err(|error| AccountArgonError::Hash(format!("hashing failed: {error}")))
    })
    .await
    .map_err(|error| account_join_error(&error))?
}

/// Verify an account password off-thread. `Ok(false)` for a wrong password
/// and for a malformed hash, exactly like
/// [`crate::local::verify_password`]; `Err` only when the blocking
/// task fails (fail closed, never `Ok(true)`).
pub async fn verify_account_password_async(
    password: &str,
    hash: &str,
) -> Result<bool, AccountArgonError> {
    let (password, hash) = (password.to_owned(), hash.to_owned());
    blocking(move || crate::local::verify_password(&password, &hash))
        .await
        .map_err(|error| account_join_error(&error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn account_wrappers_match_sync_hash_and_verify() {
        let sync_hash = crate::local::hash_password("correct horse battery staple").unwrap();
        let async_hash = hash_account_password_async("correct horse battery staple")
            .await
            .expect("hash");
        assert!(async_hash.starts_with("$argon2id$"));
        for hash in [&sync_hash, &async_hash] {
            assert_eq!(
                verify_account_password_async("correct horse battery staple", hash).await,
                Ok(true),
                "same true as sync"
            );
            assert_eq!(
                verify_account_password_async("wrong password", hash).await,
                Ok(false),
                "same false as sync"
            );
        }
        assert_eq!(
            verify_account_password_async("secret", "not-a-phc-string").await,
            Ok(false),
            "malformed hash verifies false"
        );
    }
}
