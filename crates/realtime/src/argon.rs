//! `spawn_blocking` wrappers for argon2id hashing and verification (G05).
//!
//! Argon2id with the default parameters is CPU-bound (hundreds of
//! milliseconds per call) and must never run on an async worker. Every
//! argon2id call on the WS join path and the HTTP auth paths goes through
//! [`tokio::task::spawn_blocking`] here, so callers only `.await` the
//! result. The hash parameters and verify semantics are exactly the sync
//! ones in [`super::identity`], [`super::room_security`], and
//! [`bakasync_auth`] — this module only changes *where* they run.
//!
//! A panicked or cancelled blocking task (the `JoinError` arm) maps to the
//! domain's internal error, never to a successful verify: every verify
//! wrapper returns `Result<bool, _>`, and callers fail closed on `Err`.

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use thiserror::Error;

use super::identity::IdentityError;
use bakasync_domain::room_security::RoomSecurityError;
use bakasync_domain::state::RoomState;

/// Hashing failure for account passwords. [`bakasync_auth`] has no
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

/// Map a failed blocking task to the anonymous-identity error.
fn identity_join_error(error: &tokio::task::JoinError) -> IdentityError {
    IdentityError::Internal(blocking_failed(error))
}

/// Map a failed blocking task to the room-security error.
fn room_security_join_error(error: &tokio::task::JoinError) -> RoomSecurityError {
    RoomSecurityError::Hash(blocking_failed(error))
}

/// Map a failed blocking task to the account-password error.
fn account_join_error(error: &tokio::task::JoinError) -> AccountArgonError {
    AccountArgonError::Blocking(blocking_failed(error))
}

/// Run `f` on the blocking pool. `Err` only when the task panics or is
/// cancelled — the fail-closed arm every wrapper maps into its domain error.
async fn blocking<F, T>(f: F) -> Result<T, tokio::task::JoinError>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f).await
}

/// Hash an anonymous identity secret off-thread. Same parameters as
/// [`super::identity::hash_secret`]; `Err` only when the blocking task fails.
pub async fn hash_secret_async(secret: &str) -> Result<String, IdentityError> {
    let owned = secret.to_owned();
    blocking(move || {
        super::identity::hash_secret(&owned)
            .map_err(|error| IdentityError::Internal(format!("secret hashing failed: {error}")))
    })
    .await
    .map_err(|error| identity_join_error(&error))?
}

/// Verify an anonymous identity secret off-thread. `Ok(false)` for a wrong
/// secret and for a malformed hash, exactly like
/// [`super::identity::verify_secret`]; `Err` only when the blocking task
/// fails (fail closed, never `Ok(true)`).
pub async fn verify_secret_async(secret: &str, hash: &str) -> Result<bool, IdentityError> {
    let (secret, hash) = (secret.to_owned(), hash.to_owned());
    blocking(move || super::identity::verify_secret(&secret, &hash))
        .await
        .map_err(|error| identity_join_error(&error))
}

/// Hash a join password with argon2id (default parameters). Returns the PHC
/// string and its salt. Callers reject an empty password before this.
pub fn hash_join_password(password: &str) -> Result<(String, Option<String>), RoomSecurityError> {
    let hash = Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|error| RoomSecurityError::Hash(error.to_string()))?;
    let phc = hash.to_string();
    let salt = hash.salt.map(|salt| salt.to_string());
    Ok((phc, salt))
}

/// Check a candidate against a stored PHC hash. `false` for a wrong or
/// malformed hash.
fn verify_phc(given: &str, stored: &str) -> bool {
    Argon2::default()
        .verify_password(given.as_bytes(), stored)
        .is_ok()
}

/// Set the join password on the room, synchronously. Empty passwords are
/// rejected before hashing. The request path uses [`set_join_password_async`].
pub fn set_join_password(
    state: &mut RoomState,
    password: &str,
    now_ms: i64,
) -> Result<(), RoomSecurityError> {
    if password.is_empty() {
        return Err(RoomSecurityError::EmptyPassword);
    }
    let (hash, salt) = hash_join_password(password)?;
    bakasync_domain::room_security::apply_join_password(state, hash, salt, now_ms);
    Ok(())
}

/// Check a join-password candidate, synchronously. `false` when no password
/// is set or the hash does not verify.
#[must_use]
pub fn verify_join_password(state: &RoomState, given: &str) -> bool {
    state
        .room_security
        .join_password_hash
        .as_deref()
        .is_some_and(|stored| verify_phc(given, stored))
}

/// Set the room join password off-thread. Same semantics as
/// [`set_join_password`]: an empty password is rejected before any hashing,
/// and success stores the hash plus salt, enables the gate, stamps the time,
/// and bumps `admissionVersion`.
pub async fn set_join_password_async(
    state: &mut RoomState,
    password: &str,
    now_ms: i64,
) -> Result<(), RoomSecurityError> {
    if password.is_empty() {
        return Err(RoomSecurityError::EmptyPassword);
    }
    let owned = password.to_owned();
    let (hash, salt) = blocking(move || hash_join_password(&owned))
        .await
        .map_err(|error| room_security_join_error(&error))??;
    bakasync_domain::room_security::apply_join_password(state, hash, salt, now_ms);
    Ok(())
}

/// Check a join-password candidate off-thread. `Ok(false)` when no password
/// is set or the hash does not verify; `Err` only when the blocking task
/// fails (fail closed, never `Ok(true)`).
pub async fn verify_join_password_async(
    state: &RoomState,
    given: &str,
) -> Result<bool, RoomSecurityError> {
    let Some(stored) = state.room_security.join_password_hash.clone() else {
        return Ok(false);
    };
    let owned = given.to_owned();
    blocking(move || verify_phc(&owned, &stored))
        .await
        .map_err(|error| room_security_join_error(&error))
}

/// Hash an account password off-thread. Same parameters as
/// [`bakasync_auth::local::hash_password`]; `Err` only when hashing or the
/// blocking task fails.
pub async fn hash_account_password_async(password: &str) -> Result<String, AccountArgonError> {
    let owned = password.to_owned();
    blocking(move || {
        bakasync_auth::local::hash_password(&owned)
            .map_err(|error| AccountArgonError::Hash(format!("hashing failed: {error}")))
    })
    .await
    .map_err(|error| account_join_error(&error))?
}

/// Verify an account password off-thread. `Ok(false)` for a wrong password
/// and for a malformed hash, exactly like
/// [`bakasync_auth::local::verify_password`]; `Err` only when the blocking
/// task fails (fail closed, never `Ok(true)`).
pub async fn verify_account_password_async(
    password: &str,
    hash: &str,
) -> Result<bool, AccountArgonError> {
    let (password, hash) = (password.to_owned(), hash.to_owned());
    blocking(move || bakasync_auth::local::verify_password(&password, &hash))
        .await
        .map_err(|error| account_join_error(&error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bakasync_domain::state::{OwnerKind, create_room_state};

    /// A real `JoinError` from a panicking blocking task. (Parking or aborting a
    /// blocking thread would never return: the runtime waits for blocking threads.)
    async fn real_join_error() -> tokio::task::JoinError {
        tokio::task::spawn_blocking(|| -> () { panic!("join error") })
            .await
            .expect_err("panicked task must fail")
    }

    #[tokio::test]
    async fn blocking_passes_values_and_reports_panic() {
        assert_eq!(blocking(|| 42).await.expect("value"), 42);
        let panicked = blocking(|| -> bool {
            panic!("boom");
        })
        .await;
        let join = panicked.expect_err("panic must surface as JoinError");
        assert!(join.is_panic(), "panic, not cancellation");
        let failed = real_join_error().await;
        assert!(failed.is_panic());
    }

    #[tokio::test]
    async fn join_error_maps_to_domain_errors_never_true() {
        let message = blocking_failed(&real_join_error().await);
        assert!(
            message.contains("blocking task failed"),
            "no secret or hash in: {message}"
        );
        let identity: Result<bool, IdentityError> =
            Err(identity_join_error(&real_join_error().await));
        assert!(identity.is_err());
        assert_ne!(identity.ok(), Some(true));
        let room: Result<bool, RoomSecurityError> =
            Err(room_security_join_error(&real_join_error().await));
        assert!(room.is_err());
        assert_ne!(room.ok(), Some(true));
        let account: Result<bool, AccountArgonError> =
            Err(account_join_error(&real_join_error().await));
        assert!(account.is_err());
        assert_ne!(account.ok(), Some(true));
    }

    #[tokio::test]
    async fn secret_wrappers_match_sync_hash_and_verify() {
        let secret = super::super::identity::generate_secret();
        let sync_hash = super::super::identity::hash_secret(&secret).unwrap();
        let async_hash = hash_secret_async(&secret).await.expect("hash");
        assert!(async_hash.starts_with("$argon2id$"));
        for hash in [&sync_hash, &async_hash] {
            assert!(super::super::identity::verify_secret(&secret, hash));
            assert!(
                verify_secret_async(&secret, hash).await.expect("verify"),
                "same true as sync"
            );
            assert!(
                !verify_secret_async("wrong-secret", hash)
                    .await
                    .expect("verify"),
                "same false as sync"
            );
        }
        assert!(
            !verify_secret_async(&secret, "not-a-phc-string")
                .await
                .expect("verify"),
            "malformed hash verifies false"
        );
        assert!(
            !verify_secret_async(&secret, "").await.expect("verify"),
            "empty hash verifies false"
        );
    }

    #[tokio::test]
    async fn join_password_wrappers_match_sync_set_and_verify() {
        let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        assert_eq!(
            set_join_password_async(&mut state, "", 200).await,
            Err(RoomSecurityError::EmptyPassword),
            "empty password rejected before hashing"
        );
        set_join_password_async(&mut state, "s3cret-pw", 200)
            .await
            .expect("set");
        assert!(state.room_security.join_password_enabled);
        assert_eq!(
            verify_join_password_async(&state, "s3cret-pw").await,
            Ok(true),
            "same true as sync"
        );
        assert_eq!(
            verify_join_password_async(&state, "wrong").await,
            Ok(false),
            "same false as sync"
        );
        let mut unset = create_room_state("room-2", "owner-1", OwnerKind::User, 100);
        bakasync_domain::room_security::clear_join_password(&mut unset, 300);
        assert_eq!(
            verify_join_password_async(&unset, "s3cret-pw").await,
            Ok(false),
            "no password set verifies false"
        );
    }

    #[tokio::test]
    async fn account_wrappers_match_sync_hash_and_verify() {
        let sync_hash =
            bakasync_auth::local::hash_password("correct horse battery staple").unwrap();
        let async_hash = hash_account_password_async("correct horse battery staple")
            .await
            .expect("hash");
        assert!(async_hash.starts_with("$argon2id$"));
        for hash in [&sync_hash, &async_hash] {
            assert!(bakasync_auth::local::verify_password(
                "correct horse battery staple",
                hash
            ));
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

#[cfg(test)]
mod join_password_tests {
    use super::*;
    use bakasync_domain::state::{OwnerKind, create_room_state};

    fn room() -> RoomState {
        create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
    }

    #[test]
    fn set_then_verify_true() {
        let mut s = room();
        set_join_password(&mut s, "correct horse battery staple", 100).expect("set");
        assert!(s.room_security.join_password_enabled);
        assert!(verify_join_password(&s, "correct horse battery staple"));
    }

    #[test]
    fn wrong_password_does_not_verify() {
        let mut s = room();
        set_join_password(&mut s, "correct horse battery staple", 100).expect("set");
        assert!(!verify_join_password(&s, "wrong password"));
        assert!(!verify_join_password(&s, ""));
    }

    #[test]
    fn set_rejects_empty_password() {
        let mut s = room();
        assert_eq!(
            set_join_password(&mut s, "", 100),
            Err(RoomSecurityError::EmptyPassword)
        );
        assert!(!s.room_security.join_password_enabled);
    }

    #[test]
    fn no_password_verifies_nothing() {
        assert!(!verify_join_password(&room(), "anything"));
    }
}
