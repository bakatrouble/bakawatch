//! Viewer capability: `vt=&uid=` tokens for the range route (L01, PLAN §4).
//!
//! A capability binds a viewer (`room_id`, `user_id`) to a random token and
//! to the IP that first uses it. It lives at `viewer:{room}:{user}` with a
//! 3600 s TTL, refreshed on every validated range hit. It is minted on room
//! join, re-minted on `viewer:remint`, and invalidated when the owner's
//! presence for that local media reaches zero.
//!
//! The bound IP is fixed on first HTTP use (bind-on-first-use): the WS join
//! path never sees the peer address, so minting stores an empty `bound_ip`
//! and validation locks it to the first request IP. Later requests from
//! another IP fail.

use base64::Engine as _;
use rand::RngExt as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq as _;

use crate::storage::valkey::StoreError;

/// Random bytes per viewer token (same size as the proxy tokens, PLAN §3).
pub const VIEWER_TOKEN_BYTES: usize = 32;

/// TTL for `viewer:{room}:{user}` (PLAN §4: 3600 s).
pub use crate::storage::valkey::VIEWER_CAPABILITY_TTL_SECS;

/// Stored capability: the token hash plus the viewer identity and bound IP.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerCapability {
    /// Lowercase hex SHA-256 of the `vt` token (the token itself is never
    /// stored, mirroring the anonymous identity-hash rule in §5).
    pub token_hash: String,
    /// Viewer identity from `uid=`.
    pub user_id: String,
    /// Room from the viewer key.
    pub room_id: String,
    /// IP that first used the token; empty until first use.
    #[serde(default)]
    pub bound_ip: String,
}

/// Backend errors for [`ViewerStore`].
#[derive(Debug, thiserror::Error)]
pub enum ViewerError {
    /// The store is unreachable or misbehaving.
    #[error("viewer store unavailable: {0}")]
    Unavailable(String),
}

impl From<StoreError> for ViewerError {
    fn from(err: StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}

/// Viewer-capability backend (PLAN §4 `viewer:{room}:{user}` keys).
pub trait ViewerStore: Clone + Send + Sync {
    /// Load the capability, or `Ok(None)` when absent, expired, or corrupt.
    fn viewer_get(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> impl Future<Output = Result<Option<ViewerCapability>, ViewerError>> + Send;
    /// Store the capability with a TTL in seconds.
    fn viewer_put(
        &self,
        room_id: &str,
        user_id: &str,
        cap: &ViewerCapability,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<(), ViewerError>> + Send;
    /// Refresh the TTL (sliding expiry on every validated hit).
    fn viewer_touch(
        &self,
        room_id: &str,
        user_id: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<(), ViewerError>> + Send;
    /// Delete one viewer's capability.
    fn viewer_delete(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> impl Future<Output = Result<(), ViewerError>> + Send;
    /// Delete every capability in a room (zero-presence invalidation).
    fn viewer_delete_room(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<(), ViewerError>> + Send;
    /// Validate `vt` for (`room_id`, `user_id`) from `client_ip`, binding
    /// the capability to that IP on first use and refreshing the TTL on
    /// success. The default runs the get/put/touch sequence; [`Store`]
    /// serves it with one atomic Lua step that closes the bind-on-first-use
    /// race (two concurrent first uses: exactly one binds).
    fn viewer_bind(
        &self,
        room_id: &str,
        user_id: &str,
        vt: &str,
        client_ip: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<ValidateOutcome, ViewerError>> + Send {
        async move {
            let Some(mut cap) = self.viewer_get(room_id, user_id).await? else {
                return Ok(ValidateOutcome::Invalid);
            };
            if !bool::from(
                cap.token_hash
                    .as_bytes()
                    .ct_eq(hash_viewer_token(vt).as_bytes()),
            ) {
                return Ok(ValidateOutcome::Invalid);
            }
            if cap.bound_ip.is_empty() {
                cap.bound_ip = client_ip.to_owned();
                self.viewer_put(room_id, user_id, &cap, ttl_secs).await?;
                return Ok(ValidateOutcome::Valid);
            }
            if cap.bound_ip != client_ip {
                return Ok(ValidateOutcome::Invalid);
            }
            self.viewer_touch(room_id, user_id, ttl_secs).await?;
            Ok(ValidateOutcome::Valid)
        }
    }
}

/// Mint a fresh viewer token: 32 random bytes, url-safe base64, no pad.
#[must_use]
pub fn mint_viewer_token() -> String {
    let mut bytes = [0u8; VIEWER_TOKEN_BYTES];
    rand::rng().fill(&mut bytes[..]);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Lowercase hex SHA-256 of a viewer token.
#[must_use]
pub fn hash_viewer_token(vt: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(vt.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        write!(hex, "{byte:02x}").expect("writing to a String never fails");
    }
    hex
}

/// Mint and store a capability with an unbound IP; returns the `vt` token.
pub async fn issue_viewer_capability<S: ViewerStore>(
    store: &S,
    room_id: &str,
    user_id: &str,
) -> Result<String, ViewerError> {
    let vt = mint_viewer_token();
    let cap = ViewerCapability {
        token_hash: hash_viewer_token(&vt),
        user_id: user_id.to_owned(),
        room_id: room_id.to_owned(),
        bound_ip: String::new(),
    };
    store
        .viewer_put(room_id, user_id, &cap, VIEWER_CAPABILITY_TTL_SECS)
        .await?;
    Ok(vt)
}

/// Validation result for one range request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidateOutcome {
    /// Token matches and the IP is bound (or was just bound); TTL refreshed.
    Valid,
    /// Missing/corrupt capability, token mismatch, or IP mismatch.
    Invalid,
}

/// Validate `vt` for (`room_id`, `user_id`) from `client_ip`.
///
/// The first use binds the capability to `client_ip`; later uses must match.
/// Every success refreshes the TTL (sliding expiry on activity). One
/// backend round trip via [`ViewerStore::viewer_bind`].
pub async fn validate_viewer_capability<S: ViewerStore>(
    store: &S,
    room_id: &str,
    user_id: &str,
    vt: &str,
    client_ip: &str,
) -> Result<ValidateOutcome, ViewerError> {
    store
        .viewer_bind(room_id, user_id, vt, client_ip, VIEWER_CAPABILITY_TTL_SECS)
        .await
}

/// Delete one viewer's capability.
pub async fn invalidate_viewer<S: ViewerStore>(
    store: &S,
    room_id: &str,
    user_id: &str,
) -> Result<(), ViewerError> {
    store.viewer_delete(room_id, user_id).await
}

/// Delete every capability in a room: the zero-presence invalidation.
pub async fn invalidate_room_viewers<S: ViewerStore>(
    store: &S,
    room_id: &str,
) -> Result<(), ViewerError> {
    store.viewer_delete_room(room_id).await
}

#[cfg(test)]
mod tests {
    use super::super::MemoryLocalStore;
    use super::*;

    fn store() -> MemoryLocalStore {
        MemoryLocalStore::with_clock(1_000)
    }

    #[test]
    fn minted_tokens_are_url_safe_and_unique() {
        let a = mint_viewer_token();
        let b = mint_viewer_token();
        assert_ne!(a, b);
        assert_eq!(a.len(), 43);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_eq!(hash_viewer_token(&a).len(), 64);
        assert_ne!(hash_viewer_token(&a), hash_viewer_token(&b));
    }

    #[tokio::test]
    async fn first_use_binds_ip_and_refreshes_ttl() {
        let db = store();
        let vt = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
        let before = db.viewer_expires_at("r1", "u1").unwrap();
        db.advance(100);
        assert_eq!(
            validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Valid
        );
        // First use bound the IP and rewrote the TTL from the later clock.
        assert_eq!(db.viewer_expires_at("r1", "u1").unwrap(), before + 100);
        assert_eq!(db.viewer_touches("r1", "u1"), 0);
        // Second use from the same IP refreshes via touch.
        db.advance(50);
        assert_eq!(
            validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Valid
        );
        assert_eq!(db.viewer_touches("r1", "u1"), 1);
    }

    #[tokio::test]
    async fn token_mismatch_ip_mismatch_and_unknown_viewer_fail() {
        let db = store();
        let vt = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
        assert_eq!(
            validate_viewer_capability(&db, "r1", "u1", "wrong", "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Invalid
        );
        assert_eq!(
            validate_viewer_capability(&db, "r1", "nobody", &vt, "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Invalid
        );
        assert_eq!(
            validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Valid
        );
        // Bound to 10.0.0.7 now; another IP fails.
        assert_eq!(
            validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.9")
                .await
                .unwrap(),
            ValidateOutcome::Invalid
        );
    }

    #[tokio::test]
    async fn expired_capability_is_invalid() {
        let db = store();
        let vt = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
        db.advance(VIEWER_CAPABILITY_TTL_SECS + 1);
        assert_eq!(
            validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Invalid
        );
    }

    #[tokio::test]
    async fn token_hash_comparison_accepts_right_token_and_rejects_wrong() {
        // The constant-time comparison must still accept the minted token
        // and reject any other value, including a same-length one.
        let db = store();
        let vt = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
        assert_eq!(
            validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Valid
        );
        let same_len = "w".repeat(vt.len());
        assert_ne!(same_len, vt);
        assert_eq!(
            validate_viewer_capability(&db, "r1", "u1", &same_len, "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Invalid
        );
    }

    #[tokio::test]
    async fn concurrent_first_use_binds_exactly_one_ip() {
        // Two simultaneous first uses race the bind: exactly one IP wins
        // and the loser is rejected, never overwriting the winner.
        let db = store();
        let vt = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
        let (first, second) = tokio::join!(
            tokio::spawn({
                let (db, vt) = (db.clone(), vt.clone());
                async move { validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7").await }
            }),
            tokio::spawn({
                let (db, vt) = (db.clone(), vt.clone());
                async move { validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.9").await }
            }),
        );
        let (first, second) = (first.unwrap().unwrap(), second.unwrap().unwrap());
        assert_ne!(first, second, "one bind must win, the other must lose");
        assert!(
            first == ValidateOutcome::Valid || second == ValidateOutcome::Valid,
            "the winner validates"
        );
        let winner = if first == ValidateOutcome::Valid {
            "10.0.0.7"
        } else {
            "10.0.0.9"
        };
        assert_eq!(
            validate_viewer_capability(&db, "r1", "u1", &vt, winner)
                .await
                .unwrap(),
            ValidateOutcome::Valid
        );
    }

    #[tokio::test]
    async fn room_invalidation_clears_every_viewer() {
        let db = store();
        let a = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
        let b = issue_viewer_capability(&db, "r1", "u2").await.unwrap();
        let other = issue_viewer_capability(&db, "r2", "u1").await.unwrap();
        invalidate_room_viewers(&db, "r1").await.unwrap();
        for (room, user, vt) in [("r1", "u1", a.as_str()), ("r1", "u2", b.as_str())] {
            assert_eq!(
                validate_viewer_capability(&db, room, user, vt, "10.0.0.7")
                    .await
                    .unwrap(),
                ValidateOutcome::Invalid
            );
        }
        assert_eq!(
            validate_viewer_capability(&db, "r2", "u1", &other, "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Valid
        );
        // Single-viewer invalidation is scoped to one identity.
        invalidate_viewer(&db, "r2", "u1").await.unwrap();
        assert_eq!(
            validate_viewer_capability(&db, "r2", "u1", &other, "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Invalid
        );
    }
}
