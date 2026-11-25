//! Anonymous identity: the `userId` + `userSecret` pair.
//!
//! The browser keeps the secret (localStorage, or the `#uid=` + `secret=`
//! hash on `/player` and `/control`). The server stores only an argon2id
//! hash of the secret in the `room:{id}:identity` HASH (`userId` → secret
//! hash), so a leaked database does not expose the secrets
//! and a lost secret cannot be recovered.
//!
//! This pair is for anonymous participants only. Logged-in users identify
//! by session cookie and never use it. There is no login
//! session involved here: possession of the secret *is* the identity.
//!
//! Hashing uses the same primitive as account and room passwords
//! (`argon2` crate, argon2id, default parameters); verification goes
//! through the crate's constant-time verify, never a handrolled comparison.
pub mod argon;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng as _;
use thiserror::Error;

/// Errors from anonymous-identity hashing and persistence.
#[derive(Debug, Error)]
pub enum IdentityError {
    /// The underlying Valkey command failed.
    #[error(transparent)]
    Store(#[from] bakawatch_store::valkey::StoreError),
    /// The stored PHC hash did not parse (surfaces only from
    /// [`store_identity`]; [`verify_secret`] maps this to `false`).
    #[error(transparent)]
    PasswordHash(#[from] argon2::password_hash::Error),
    /// The blocking hash/verify task panicked or was cancelled. The async
    /// wrappers ([`crate::identity::argon`]) surface this; callers fail closed on it.
    #[error("hashing task failed: {0}")]
    Internal(String),
}

/// Generate a fresh anonymous user secret: 32 random bytes from the default
/// secure RNG, base64url-encoded without padding (43 ASCII characters).
#[must_use]
pub fn generate_secret() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Hash a user secret with argon2id (default parameters) and a fresh random
/// salt. Returns the PHC string (starts with `$argon2id$`), which is what
/// [`store_identity`] persists. Fails only when the secret exceeds argon2's
/// length cap or the allocator is exhausted; callers map the error into
/// their domain type (fail closed).
pub fn hash_secret(secret: &str) -> Result<String, argon2::password_hash::Error> {
    Argon2::default()
        .hash_password(secret.as_bytes())
        .map(|hash| hash.to_string())
}

/// Check a candidate secret against a stored PHC hash with the crate's
/// constant-time verify. Returns `false` for a wrong secret and for a
/// malformed hash (no error detail leaks to the caller).
/// Whether `secret` verifies against the stored identity `hash`; `None`
/// (no stored row) never matches.
#[must_use]
pub fn stored_identity_matches(hash: Option<&str>, secret: &str) -> bool {
    hash.is_some_and(|hash| verify_secret(secret, hash))
}

#[must_use]
pub fn verify_secret(secret: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(secret.as_bytes(), &parsed)
        .is_ok()
}

/// Persist (or rotate) an anonymous identity: stores the argon2id hash of
/// `secret` under `user_id` in `room:{room_id}:identity`. The plaintext
/// secret never touches Valkey. Hashing runs on the blocking pool via
/// [`crate::identity::argon::hash_secret_async`].
pub async fn store_identity(
    store: &bakawatch_store::Store,
    room_id: &str,
    user_id: &str,
    secret: &str,
) -> Result<(), IdentityError> {
    let hash = crate::identity::argon::hash_secret_async(secret).await?;
    store
        .live
        .set_identity_hash(room_id, user_id, &hash)
        .await?;
    Ok(())
}

/// Check a presented secret against the stored hash for `user_id` in
/// `room:{room_id}:identity`. Returns `Ok(false)` for an unknown user —
/// the only signal a caller gets, so enumeration learns nothing beyond
/// that. Verification runs on the blocking pool via
/// [`crate::identity::argon::verify_secret_async`]; a blocking failure is `Err`
/// (fail closed), never `Ok(false)`.
pub async fn verify_identity(
    store: &bakawatch_store::Store,
    room_id: &str,
    user_id: &str,
    secret: &str,
) -> Result<bool, IdentityError> {
    let stored: Option<String> = store.live.identity_hash(room_id, user_id).await?;
    match stored {
        Some(hash) => crate::identity::argon::verify_secret_async(secret, &hash).await,
        None => Ok(false),
    }
}
