use crate::support::{generate_secret, verify_identity};
use bakawatch_realtime::identity::*;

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
#[tokio::test]
async fn live_valkey_identity_roundtrip() {
    let store = bakawatch_store::test_helpers::live_store().await;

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
        .live
        .identity_hash(&room_id, "u1")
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
}
