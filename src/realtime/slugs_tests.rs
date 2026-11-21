use super::*;

#[test]
fn validation_table() {
    for valid in ["a", "my-room_42", "x-y_z-9", &"s".repeat(128)] {
        assert!(is_valid_slug(valid), "{valid:?} should be valid");
        assert_eq!(normalize_custom_slug(valid).expect("valid"), valid);
    }
    // Uppercase is lowercased, surrounding whitespace trimmed.
    assert_eq!(
        normalize_custom_slug("  My-ROOM_7 ").expect("norm"),
        "my-room_7"
    );
    // Too long, empty, bad chars.
    for invalid in [
        "",
        "   ",
        &"s".repeat(129),
        "has space",
        "dot.name",
        "ünïcode",
        "a/b",
        "UPPER_TOO_LONG_".repeat(20).as_str(),
    ] {
        assert!(
            normalize_custom_slug(invalid).is_err(),
            "{invalid:?} invalid"
        );
    }
    assert!(!is_valid_slug(&"s".repeat(129)));
    // Reserved names, in any case.
    for reserved in RESERVED_SLUGS {
        assert!(
            normalize_custom_slug(reserved).is_err(),
            "{reserved} reserved"
        );
        assert!(
            normalize_custom_slug(&reserved.to_uppercase()).is_err(),
            "{reserved} reserved in uppercase"
        );
    }
    // Error reasons match the wire codes.
    assert_eq!(SlugError::Invalid.reason(), "slug_invalid");
    assert_eq!(SlugError::Taken.reason(), "slug_taken");
    assert_eq!(SlugError::RetriesExhausted.reason(), "slug_taken");
}

#[test]
fn random_slug_charset() {
    for _ in 0..500 {
        let slug = generate_random_slug();
        assert!(is_valid_slug(&slug), "{slug:?} must match [a-z0-9_-]");
        assert_eq!(slug.to_lowercase(), slug, "{slug:?} must be lowercase");
        assert!(looks_like_random_slug(&slug), "{slug:?} must look random");
    }
    // Custom slugs fail the shape check (membership, not dash count).
    for custom in [
        "my-room",
        "a-b-c",
        "my-cool-room",
        "UPPER-X-Y",
        "x-y",
        "a-b-c-d",
    ] {
        assert!(!looks_like_random_slug(custom), "{custom:?} is custom");
    }
}

/// The claim/release Lua scripts parse the state JSON for `ownerId` /
/// `ownerKind` (`user`), so the serialized field names are a contract:
/// a rename here must update both scripts.
#[test]
fn claim_scripts_owner_field_contract() {
    use crate::realtime::state::{OwnerKind, create_room_state};
    let owned = create_room_state("r1", "u1", OwnerKind::User, 7);
    let json = serde_json::to_string(&owned).expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&json).expect("parse");
    assert_eq!(value["ownerId"], "u1");
    assert_eq!(value["ownerKind"], "user");
    let anon = create_room_state("r2", "a1", OwnerKind::Anonymous, 7);
    let json = serde_json::to_string(&anon).expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&json).expect("parse");
    assert_eq!(value["ownerKind"], "anonymous");
}

fn live_url() -> String {
    std::env::var("VALKEY_TEST_URL")
        .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:PORT)")
}

fn unique_tag() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{}-{}", std::process::id(), nanos % 1_000_000_000)
}

async fn is_indexed(store: &Store, slug: &str) -> bool {
    const SISMEMBER: &str = "return redis.call('SISMEMBER', KEYS[1], ARGV[1])";
    let present: i32 = store
        .eval(SISMEMBER, &[keys::room_index()], &[slug])
        .await
        .expect("sismember");
    present == 1
}

/// Live-Valkey race: N concurrent claims for one slug yield exactly one
/// winner; release frees the slug. Ignored by default; run with a real
/// Valkey, e.g.: `VALKEY_TEST_URL=redis://127.0.0.1:PORT cargo test -- --ignored`
#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
#[tokio::test]
async fn live_valkey_slug_claim_race() {
    let store = Store::connect(&live_url()).await.expect("connect");
    let tag = unique_tag();
    let slug = format!("race-{tag}");
    release_slug(&store, &slug).await.expect("pre-clean");

    let mut tasks = Vec::new();
    for _ in 0..16 {
        let s = store.clone();
        let id = slug.clone();
        tasks.push(tokio::spawn(async move {
            claim_custom_slug(&s, &id, "{}").await
        }));
    }
    let mut wins = 0;
    for task in tasks {
        match task.await.expect("join").map(|_| ()) {
            Ok(()) => wins += 1,
            Err(SlugError::Taken) => {}
            Err(other) => panic!("unexpected claim error: {other}"),
        }
    }
    assert_eq!(wins, 1, "exactly one concurrent claim must win");
    assert!(
        is_indexed(&store, &slug).await,
        "winner must be in room:index"
    );

    // Random claim lands a valid slug; release frees state + index entry.
    let random = claim_random_slug(&store, |_| Ok(r#"{"random":true}"#.to_owned()))
        .await
        .expect("random claim");
    assert!(is_valid_slug(&random));
    release_slug(&store, &random).await.expect("release random");
    assert_eq!(
        store.get(&keys::room_state(&random)).await.expect("get"),
        None
    );
    assert!(!is_indexed(&store, &random).await);

    release_slug(&store, &slug).await.expect("cleanup");
    assert_eq!(
        store.get(&keys::room_state(&slug)).await.expect("get"),
        None
    );
    assert!(!is_indexed(&store, &slug).await);
}

/// Live-Valkey: custom claim is idempotent-safe (second claim loses) and
/// release allows an immediate re-claim of the same slug.
#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
#[tokio::test]
async fn live_valkey_slug_reclaim_after_release() {
    let store = Store::connect(&live_url()).await.expect("connect");
    let slug = format!("reclaim-{}", unique_tag());
    release_slug(&store, &slug).await.expect("pre-clean");

    claim_custom_slug(&store, &slug, r#"{"v":1}"#)
        .await
        .expect("first");
    assert!(
        claim_custom_slug(&store, &slug, r#"{"v":2}"#)
            .await
            .is_err()
    );
    assert_eq!(
        store
            .get(&keys::room_state(&slug))
            .await
            .expect("get")
            .as_deref(),
        Some(r#"{"v":1}"#),
        "loser must not overwrite the winner's state"
    );
    release_slug(&store, &slug).await.expect("release");
    claim_custom_slug(&store, &slug, r#"{"v":3}"#)
        .await
        .expect("re-claim");
    release_slug(&store, &slug).await.expect("cleanup");
}
