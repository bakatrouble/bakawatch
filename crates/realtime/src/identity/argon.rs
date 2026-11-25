//! `spawn_blocking` wrappers for argon2id hashing and verification (G05).
//!
//! Argon2id with the default parameters is CPU-bound (hundreds of
//! milliseconds per call) and must never run on an async worker. Every
//! argon2id call on the WS join path and the HTTP auth paths goes through
//! [`tokio::task::spawn_blocking`] here, so callers only `.await` the
//! result. The hash parameters and verify semantics are exactly the sync
//! ones in [`crate::identity`], [`super::room_security`], and
//! [`bakawatch_auth`] — this module only changes *where* they run.
//!
//! A panicked or cancelled blocking task (the `JoinError` arm) maps to the
//! domain's internal error, never to a successful verify: every verify
//! wrapper returns `Result<bool, _>`, and callers fail closed on `Err`.

use argon2::{Argon2, PasswordHasher, PasswordVerifier};

use crate::identity::IdentityError;
use crate::room::security::RoomSecurityError;
use bakawatch_schema::room::RoomState;

/// Shared `JoinError` message: carries no secret and no hash.
#[must_use]
pub fn blocking_failed(error: &tokio::task::JoinError) -> String {
    format!("argon2 blocking task failed: {error}")
}

/// Map a failed blocking task to the anonymous-identity error.
#[must_use]
pub fn identity_join_error(error: &tokio::task::JoinError) -> IdentityError {
    IdentityError::Internal(blocking_failed(error))
}

/// Map a failed blocking task to the room-security error.
#[must_use]
pub fn room_security_join_error(error: &tokio::task::JoinError) -> RoomSecurityError {
    RoomSecurityError::Hash(blocking_failed(error))
}

/// Run `f` on the blocking pool. `Err` only when the task panics or is
/// cancelled — the fail-closed arm every wrapper maps into its domain error.
pub async fn blocking<F, T>(f: F) -> Result<T, tokio::task::JoinError>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f).await
}

/// Hash an anonymous identity secret off-thread. Same parameters as
/// [`crate::identity::hash_secret`]; `Err` only when the blocking task fails.
pub async fn hash_secret_async(secret: &str) -> Result<String, IdentityError> {
    let owned = secret.to_owned();
    blocking(move || {
        crate::identity::hash_secret(&owned)
            .map_err(|error| IdentityError::Internal(format!("secret hashing failed: {error}")))
    })
    .await
    .map_err(|error| identity_join_error(&error))?
}

/// Verify an anonymous identity secret off-thread. `Ok(false)` for a wrong
/// secret and for a malformed hash, exactly like
/// [`crate::identity::verify_secret`]; `Err` only when the blocking task
/// fails (fail closed, never `Ok(true)`).
pub async fn verify_secret_async(secret: &str, hash: &str) -> Result<bool, IdentityError> {
    let (secret, hash) = (secret.to_owned(), hash.to_owned());
    blocking(move || crate::identity::verify_secret(&secret, &hash))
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
    crate::room::security::apply_join_password(state, hash, salt, now_ms);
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
    crate::room::security::apply_join_password(state, hash, salt, now_ms);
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
