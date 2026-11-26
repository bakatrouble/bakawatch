//! Atomic creation on live Valkey and SQL: a failure after the slug claim
//! leaves no residue, and the same slug can be claimed again afterwards.

use bakawatch_realtime::room::lifecycle::admission::*;
use bakawatch_realtime::room::lifecycle::slugs;
use bakawatch_schema::room::caller::{Caller, SiteRole};
use bakawatch_schema::room::{OwnerKind, create_room_state};
use bakawatch_store::test_helpers::{live_store, plant_identity_wrong_type};
use bakawatch_store::{RoomRegistration, Store};

fn test_config() -> bakawatch_realtime::config::WsConfig {
    let mut config = bakawatch_realtime::config::WsConfig::test_config();
    config.allow_anonymous = true;
    config
}

fn anon() -> Caller {
    Caller::Anonymous {
        user_id: "anon-1".to_owned(),
        user_secret: "secret-1".to_owned(),
    }
}

fn account() -> Caller {
    Caller::Account {
        user_id: "user-1".to_owned(),
        site_role: SiteRole::User,
    }
}

fn unique_slug(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{prefix}-{}-{}", std::process::id(), nanos % 1_000_000_000)
}

/// The claimed JSON a create writes for a permanent custom room.
fn claim_json(slug: &str, owner: &str, kind: OwnerKind) -> String {
    let mut state = create_room_state(slug, owner, kind, 1);
    state.permanent = true;
    serde_json::to_string(&state).expect("json")
}

/// No trace of `slug` remains: live key, index entry, identity row, SQL row.
async fn assert_no_residue(store: &Store, slug: &str) {
    assert!(
        !store.live.room_exists(slug).await.expect("live read"),
        "live key remains"
    );
    assert!(
        !store.live.slug_indexed(slug).await.expect("index read"),
        "index entry remains"
    );
    assert_eq!(
        store
            .live
            .identity_hash(slug, "anon-1")
            .await
            .expect("identity read"),
        None,
        "identity row remains"
    );
    assert!(
        store
            .rooms
            .find_room(slug)
            .await
            .expect("sql read")
            .is_none(),
        "SQL registry row remains"
    );
}

/// The identity write fails for real after the claim (a `WRONGTYPE` key at
/// the identity slot). The creation must release the claim: no live key, no
/// index entry, no identity row, no SQL row, and the slug claims again.
#[tokio::test]
async fn identity_failure_after_claim_releases_the_claim() {
    let store = live_store().await;
    let slug = unique_slug("atomic-identity");
    plant_identity_wrong_type(&store, &slug)
        .await
        .expect("plant");
    let claimed = slugs::claim_custom_slug(
        &store,
        &slug,
        &claim_json(&slug, "anon-1", OwnerKind::Anonymous),
    )
    .await
    .expect("claim");
    assert!(
        store.live.room_exists(&claimed).await.expect("live read"),
        "the claim wrote the live record before the failing step"
    );

    let error = finish_claim(&store, &anon(), &claimed)
        .await
        .expect_err("the identity write must fail");
    assert!(matches!(error, AdmissionError::Identity(_)), "{error}");
    assert_no_residue(&store, &slug).await;

    // Free again: the same slug claims, and the identity step now succeeds.
    let reclaimed = slugs::claim_custom_slug(
        &store,
        &slug,
        &claim_json(&slug, "anon-1", OwnerKind::Anonymous),
    )
    .await
    .expect("slug is free again");
    finish_claim(&store, &anon(), &reclaimed)
        .await
        .expect("second attempt completes");
    assert!(
        store
            .live
            .identity_hash(&slug, "anon-1")
            .await
            .expect("identity read")
            .is_some(),
        "the owner's identity is stored"
    );
    store.live.release_claim(&slug).await.expect("cleanup");
}

/// A registry row for the slug while no live record exists: the claim is
/// refused as `slug_taken`, leaves the other row alone, and nothing of the
/// refused create remains. Once the row is removed the same request succeeds.
#[tokio::test]
async fn create_refused_by_a_registry_row_leaves_nothing_and_retry_succeeds() {
    let store = live_store().await;
    let config = test_config();
    let slug = unique_slug("atomic-conflict");
    store
        .rooms
        .register_room(RoomRegistration {
            slug: &slug,
            owner_id: "someone-else",
            owner_kind: OwnerKind::User,
            permanent: true,
            display_name: None,
            now_ms: 1,
        })
        .await
        .expect("pre-insert")
        .expect("registry row");

    let error = create_room(&store, &account(), Some(&slug), &config)
        .await
        .expect_err("slug is taken by the registry row");
    assert_eq!(error.to_string(), "room request rejected: slug_taken");
    assert!(
        !store.live.room_exists(&slug).await.expect("live read"),
        "a refused create writes no live key"
    );
    assert!(!store.live.slug_indexed(&slug).await.expect("index read"));
    let kept = store
        .rooms
        .find_room(&slug)
        .await
        .expect("sql read")
        .expect("the other row stays");
    assert_eq!(kept.owner_id, "someone-else");

    store
        .rooms
        .remove_room(&slug)
        .await
        .expect("remove the conflicting row");
    let claimed = create_room(&store, &account(), Some(&slug), &config)
        .await
        .expect("retry with the slug free");
    assert_eq!(claimed, slug);
    let state = store
        .live
        .get_state(&slug)
        .await
        .expect("read")
        .expect("winner's record");
    assert_eq!(state.owner_id, "user-1");
    store.live.release_claim(&slug).await.expect("cleanup");
}
