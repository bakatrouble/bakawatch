use bakawatch_realtime::room::lifecycle::slugs::*;
use bakawatch_store::slugs::{RESERVED_SLUGS, is_valid_slug};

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

/// The claim/release scripts parse the state JSON for `ownerId` /
/// `ownerKind` (`user`), so the serialized field names are a contract:
/// a rename here must update the store scripts
/// ([`bakawatch_store::store::ops::RELEASE_SLUG_SCRIPT`]).
#[test]
fn claim_scripts_owner_field_contract() {
    use bakawatch_schema::room::OwnerKind;
    use bakawatch_schema::room::create_room_state;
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

fn unique_tag() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{}-{}", std::process::id(), nanos % 1_000_000_000)
}

async fn is_indexed(store: &bakawatch_store::Store, slug: &str) -> bool {
    store.live.slug_indexed(slug).await.expect("sismember")
}

/// Live-Valkey race: N concurrent claims for one slug yield exactly one
/// winner; release frees the slug. Ignored by default; run with a real
/// Valkey, e.g.: `VALKEY_TEST_URL=redis://127.0.0.1:PORT cargo test -- --ignored`
#[tokio::test]
async fn live_valkey_slug_claim_race() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let tag = unique_tag();
    let slug = format!("race-{tag}");
    store.live.release_claim(&slug).await.expect("pre-clean");

    let valid = serde_json::to_string(&bakawatch_schema::room::create_room_state(
        &slug,
        "u1",
        bakawatch_schema::room::OwnerKind::User,
        1,
    ))
    .expect("state serializes");
    let mut tasks = Vec::new();
    for _ in 0..16 {
        let (s, id, json) = (store.clone(), slug.clone(), valid.clone());
        tasks.push(tokio::spawn(async move {
            claim_custom_slug(&s, &id, &json).await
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
    let random = claim_random_slug(&store, |candidate| {
        Ok(
            serde_json::to_string(&bakawatch_schema::room::create_room_state(
                candidate,
                "u1",
                bakawatch_schema::room::OwnerKind::User,
                1,
            ))
            .expect("state serializes"),
        )
    })
    .await
    .expect("random claim");
    assert!(is_valid_slug(&random));
    store
        .live
        .release_claim(&random)
        .await
        .expect("release random");
    assert!(store.live.get_state(&random).await.expect("get").is_none());
    assert!(!is_indexed(&store, &random).await);

    store.live.release_claim(&slug).await.expect("cleanup");
    assert!(store.live.get_state(&slug).await.expect("get").is_none());
    assert!(!is_indexed(&store, &slug).await);
}

/// Live-Valkey: custom claim is idempotent-safe (second claim loses) and
/// release allows an immediate re-claim of the same slug.
#[tokio::test]
async fn live_valkey_slug_reclaim_after_release() {
    use bakawatch_schema::room::OwnerKind;
    use bakawatch_schema::room::create_room_state;

    let store = bakawatch_store::test_helpers::live_store().await;
    let slug = format!("reclaim-{}", unique_tag());
    store.live.release_claim(&slug).await.expect("pre-clean");
    let mut winner = create_room_state(&slug, "u1", OwnerKind::User, 1_000);
    winner.display_name = Some("winner".to_owned());
    let winner_json = serde_json::to_string(&winner).expect("winner json");

    claim_custom_slug(&store, &slug, &winner_json)
        .await
        .expect("first");
    let mut loser = winner.clone();
    loser.display_name = Some("loser".to_owned());
    let loser_json = serde_json::to_string(&loser).expect("loser json");
    assert!(claim_custom_slug(&store, &slug, &loser_json).await.is_err());
    assert_eq!(
        store
            .live
            .get_state(&slug)
            .await
            .expect("get")
            .expect("room stored")
            .display_name
            .as_deref(),
        Some("winner"),
        "loser must not overwrite the winner's state"
    );
    store.live.release_claim(&slug).await.expect("release");
    claim_custom_slug(&store, &slug, &loser_json)
        .await
        .expect("re-claim");
    store.live.release_claim(&slug).await.expect("cleanup");
}
