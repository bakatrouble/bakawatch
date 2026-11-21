//! Media proxy endpoint: token mint + token store (T20, PLAN §2.2 + §4).
//!
//! Thin re-export of [`bakasync_domain::tokens`] (SYNC-204 step 3): payload,
//! meta, errors, helpers, and mint functions live in the domain crate. The
//! `From<StoreError>` conversion stays here — the domain crate must not
//! depend on storage. Behaviour is unchanged; `realtime` imports from the
//! domain crate directly.

pub use bakasync_domain::tokens::{
    MintError, MintMeta, PROXY_TOKEN_BYTES, ProxyPayload, TokenStoreError, generate_token,
    url_sha256_hex,
};

impl From<crate::storage::valkey::StoreError> for TokenStoreError {
    fn from(err: crate::storage::valkey::StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tokens_are_url_safe_and_unique() {
        let a = generate_token();
        let b = generate_token();
        assert_ne!(a, b);
        assert_eq!(a.len(), 43);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }

    #[test]
    fn url_hash_is_stable_lowercase_hex() {
        let hash = url_sha256_hex("https://cdn.example/v.mp4");
        assert_eq!(hash, url_sha256_hex("https://cdn.example/v.mp4"));
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(hash, url_sha256_hex("https://cdn.example/other.mp4"));
    }

    #[test]
    fn payload_round_trips_through_json() {
        let payload = ProxyPayload {
            url: "https://cdn.example/v.mp4".to_owned(),
            playlist_body: None,
            referer: Some("https://app.example/".to_owned()),
            user_agent: None,
            room_id: Some("room-1".to_owned()),
            media_id: None,
            created_at_ms: 7,
        };
        let json = serde_json::to_string(&payload).expect("serializes");
        let back: ProxyPayload = serde_json::from_str(&json).expect("parses");
        assert_eq!(back, payload);
        assert!(serde_json::from_str::<ProxyPayload>("{oops").is_err());
    }
}
