use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::hub::backend::RoomBackend;
use bakawatch_realtime::hub::room_cache::*;
use bakawatch_realtime::room::store::decode_state_message;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;
use bakawatch_store::publish::{STATE_PUBLISH_MAX_BYTES, state_publish_payload};
use std::collections::HashMap;
use std::time::Duration;

fn sample(room: &str, revision: u64) -> RoomState {
    let mut state = create_room_state(room, "u1", OwnerKind::User, 1_700_000_000_000);
    state.revision = revision;
    state
}

/// State whose JSON exceeds the inline limit (revision-only publish).
fn big(room: &str, revision: u64) -> RoomState {
    let mut state = sample(room, revision);
    let item = bakawatch_schema::room::PlaylistItem {
        id: "big".to_owned(),
        extra: HashMap::from([(
            "blob".to_owned(),
            serde_json::Value::String("x".repeat(STATE_PUBLISH_MAX_BYTES)),
        )]),
        ..Default::default()
    };
    state.playlist.push(item);
    assert!(serde_json::to_string(&state).expect("json").len() > STATE_PUBLISH_MAX_BYTES);
    state
}

#[test]
fn payload_carries_state_up_to_64kib_then_revision_only() {
    let (rev, inline) =
        decode_state_message(&state_publish_payload(&sample("r", 7))).expect("decode");
    assert_eq!(rev, 7);
    assert_eq!(inline.expect("inline").revision, 7);
    let (rev, inline) = decode_state_message(&state_publish_payload(&big("r", 9))).expect("decode");
    assert_eq!(rev, 9);
    assert!(inline.is_none(), "oversize rooms publish revision only");
    assert!(decode_state_message("not json").is_none());
}

#[tokio::test]
async fn stale_inline_state_is_ignored_without_get() {
    let backend = RoomBackend::new(bakawatch_store::test_helpers::live_store().await);
    let cache = RoomCache::default();
    assert!(cache.insert_newer(sample("r", 5)).await);
    apply_payload(
        "r",
        &cache,
        &backend,
        &state_publish_payload(&sample("r", 4)),
    )
    .await;
    assert_eq!(cache.get("r").await.expect("cached").revision, 5);
}

#[tokio::test]
async fn revision_only_message_costs_one_get() {
    let backend = RoomBackend::new(bakawatch_store::test_helpers::live_store().await);
    let live = backend.store().live.clone();
    live.put_state(&sample("r", 6)).await.expect("seed");
    let seeded = live.get_state("r").await.expect("read").expect("room");
    let revision = seeded.revision;
    let cache = RoomCache::default();
    let mut older = seeded.clone();
    older.revision = revision.saturating_sub(1);
    assert!(cache.insert_newer(older).await);
    apply_payload(
        "r",
        &cache,
        &backend,
        &format!("{{\"revision\":{revision},\"state\":null}}"),
    )
    .await;
    assert_eq!(cache.get("r").await.expect("cached").revision, revision);
}

#[tokio::test]
async fn respawned_subscriber_resyncs_after_evict() {
    let state = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
    state
        .backend()
        .store()
        .live
        .put_state(&sample("r", 1))
        .await
        .expect("seed");
    let cache = state.room_cache().clone();
    cache.ensure_subscriber("r", &state);
    for _ in 0..50 {
        if cache.get("r").await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(cache.get("r").await.is_some(), "resync fills the cache");
    cache.evict("r").await;
    cache.ensure_subscriber("r", &state);
    for _ in 0..50 {
        if cache.get("r").await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(cache.get("r").await.is_some());
    cache.evict("r").await;
}

/// Live pub/sub round trip through the store's room channel.
#[tokio::test]
async fn live_state_pubsub_updates_cache() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let room = format!("t112-live-{stamp}");
    let state = RoomHub::new(store.clone());
    let mut saved = sample(&room, 0);
    store.live.put_state(&saved).await.expect("put");
    state.room_cache().ensure_subscriber(&room, &state);
    for _ in 0..50 {
        if state.room_cache().get(&room).await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        state.room_cache().get(&room).await.is_some(),
        "resync fills cache"
    );
    saved.structural_revision = 2;
    store.live.put_state(&saved).await.expect("put rev 1");
    let expected = store
        .live
        .get_state(&room)
        .await
        .expect("read")
        .expect("room")
        .revision;
    let mut seen = None;
    for _ in 0..50 {
        seen = state.room_cache().get(&room).await;
        if seen.as_ref().is_some_and(|s| s.revision == expected) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(seen.expect("cached").structural_revision, 2);
    state.room_cache().evict(&room).await;
}

#[test]
fn announced_revision_keeps_the_highest_one() {
    let cache = RoomCache::default();
    assert_eq!(cache.announced_revision("r"), None);
    cache.note_announced("r", 7);
    cache.note_announced("r", 5);
    assert_eq!(cache.announced_revision("r"), Some(7));
    cache.note_announced("r", 9);
    assert_eq!(cache.announced_revision("r"), Some(9));
}

#[tokio::test]
async fn evict_forgets_the_announced_revision() {
    let cache = RoomCache::default();
    cache.note_announced("r", 4);
    cache.evict("r").await;
    assert_eq!(cache.announced_revision("r"), None);
}
