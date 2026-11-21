//! Anonymous identity: the `userId` + `userSecret` pair (`PLAN.md` §5).
//!
//! The browser keeps the secret (localStorage, or the `#uid=` + `secret=`
//! hash on `/player` and `/control`). The server stores only an argon2id
//! hash of the secret in the `room:{id}:identity` HASH (`userId` → secret
//! hash, `PLAN.md` §4), so a leaked database does not expose the secrets
//! and a lost secret cannot be recovered.
//!
//! This pair is for anonymous participants only. Logged-in users identify
//! by session cookie and never use it (`PLAN.md` §5). There is no login
//! session involved here: possession of the secret *is* the identity.
//!
//! Hashing uses the same primitive as account and room passwords
//! (`argon2` crate, argon2id, default parameters); verification goes
//! through the crate's constant-time verify, never a handrolled comparison.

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
    Store(#[from] crate::storage::valkey::StoreError),
    /// The stored PHC hash did not parse (surfaces only from
    /// [`store_identity`]; [`verify_secret`] maps this to `false`).
    #[error(transparent)]
    PasswordHash(#[from] argon2::password_hash::Error),
    /// The blocking hash/verify task panicked or was cancelled. The async
    /// wrappers ([`super::argon`]) surface this; callers fail closed on it.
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
/// [`super::argon::hash_secret_async`].
pub async fn store_identity(
    store: &crate::storage::valkey::Store,
    room_id: &str,
    user_id: &str,
    secret: &str,
) -> Result<(), IdentityError> {
    let hash = super::argon::hash_secret_async(secret).await?;
    store
        .hset(
            &crate::storage::valkey::keys::room_identity(room_id),
            user_id,
            &hash,
        )
        .await?;
    Ok(())
}

/// Check a presented secret against the stored hash for `user_id` in
/// `room:{room_id}:identity`. Returns `Ok(false)` for an unknown user —
/// the only signal a caller gets, so enumeration learns nothing beyond
/// that. Verification runs on the blocking pool via
/// [`super::argon::verify_secret_async`]; a blocking failure is `Err`
/// (fail closed), never `Ok(false)`.
pub async fn verify_identity(
    store: &crate::storage::valkey::Store,
    room_id: &str,
    user_id: &str,
    secret: &str,
) -> Result<bool, IdentityError> {
    let stored: Option<String> = store
        .hget(
            &crate::storage::valkey::keys::room_identity(room_id),
            user_id,
        )
        .await?;
    match stored {
        Some(hash) => super::argon::verify_secret_async(secret, &hash).await,
        None => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_base64url(c: char) -> bool {
        c.is_ascii_alphanumeric() || c == '-' || c == '_'
    }

    #[test]
    fn generated_secret_is_32_bytes_base64url() {
        for _ in 0..16 {
            let secret = generate_secret();
            assert_eq!(secret.len(), 43, "32 bytes encode to 43 chars");
            assert!(secret.chars().all(is_base64url), "url-safe alphabet");
        }
        assert_ne!(generate_secret(), generate_secret(), "secrets vary");
    }

    #[test]
    fn hash_then_verify_roundtrip() {
        let secret = generate_secret();
        let hash = hash_secret(&secret).unwrap();
        assert!(verify_secret(&secret, &hash));
        assert!(!verify_secret("wrong-secret", &hash));
    }

    #[test]
    fn phc_string_names_argon2id() {
        let hash = hash_secret("candidate").unwrap();
        assert!(
            hash.starts_with("$argon2id$"),
            "PHC string must name argon2id, got: {hash}"
        );
    }

    #[test]
    fn malformed_hash_verifies_false() {
        assert!(!verify_secret("secret", "not-a-phc-string"));
        assert!(!verify_secret("secret", ""));
    }

    /// Live-Valkey round-trip for the identity HASH. Ignored by default;
    /// run with a real Valkey, e.g.:
    /// `VALKEY_TEST_URL=redis://127.0.0.1:6399 cargo test -- --ignored`
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_valkey_identity_roundtrip() {
        let url = std::env::var("VALKEY_TEST_URL")
            .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
        let store = crate::storage::valkey::Store::connect(&url)
            .await
            .expect("connect to Valkey");

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let room_id = format!("t06-test-{stamp}");
        let secret = generate_secret();

        assert!(
            !verify_identity(&store, &room_id, "u1", &secret)
                .await
                .expect("verify unknown user"),
            "unknown user verifies false"
        );

        store_identity(&store, &room_id, "u1", &secret)
            .await
            .expect("store identity");

        let stored: Option<String> = store
            .hget(&crate::storage::valkey::keys::room_identity(&room_id), "u1")
            .await
            .expect("read back hash");
        let stored = stored.expect("hash present after store");
        assert_ne!(stored, secret, "only the hash is persisted");
        assert!(stored.starts_with("$argon2id$"));

        assert!(
            verify_identity(&store, &room_id, "u1", &secret)
                .await
                .expect("verify correct secret")
        );
        assert!(
            !verify_identity(&store, &room_id, "u1", "wrong-secret")
                .await
                .expect("verify wrong secret"),
            "wrong secret verifies false"
        );
        assert!(
            !verify_identity(&store, &room_id, "nobody", &secret)
                .await
                .expect("verify unknown user again"),
            "unknown user still verifies false"
        );

        store
            .del(&crate::storage::valkey::keys::room_identity(&room_id))
            .await
            .expect("cleanup");
    }
}
