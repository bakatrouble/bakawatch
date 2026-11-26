use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::hub::ticker::*;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::shared::FanoutEvent;
use std::time::Duration;

fn sample(room: &str, revision: u64, structural: u64) -> bakawatch_schema::room::RoomState {
    let mut state = create_room_state(room, "u1", OwnerKind::User, 1_700_000_000_000);
    state.revision = revision;
    state.structural_revision = structural;
    state
}

/// Live store holding `room` at revision 5 with one member joined so the
/// ticker stays alive.
async fn started_state(room: &str) -> (RoomHub, bakawatch_realtime::hub::rooms::SocketId) {
    let state = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
    state
        .backend()
        .store()
        .live
        .put_state(&sample(room, 5, 3))
        .await
        .expect("seed");
    let sock = state.registry().alloc_socket();
    state.registry().join(room, sock, None).await;
    (state, sock)
}

/// Next event of `type` within the timeout.
async fn next_of(
    rx: &mut tokio::sync::broadcast::Receiver<FanoutEvent>,
    want: &str,
    timeout_each_ms: u64,
    tries: usize,
) -> Option<serde_json::Value> {
    for _ in 0..tries {
        match tokio::time::timeout(Duration::from_millis(timeout_each_ms), rx.recv()).await {
            Ok(Ok(ev)) if ev.value["type"] == want => return Some(ev.value),
            _ => {}
        }
    }
    None
}

#[tokio::test]
async fn presence_batches_come_from_cache() {
    let room = "ticker-cache-1";
    let (state, _sock) = started_state(room).await;
    let mut rx = state.subscribe();
    ensure_started(room, state.clone());
    let first = next_of(&mut rx, "presence:batch", 500, 10).await;
    assert!(first.is_some(), "presence batch fires from cache");
    let second = next_of(&mut rx, "presence:batch", 500, 10).await;
    assert!(second.is_some(), "presence batches repeat on cadence");
    // A write publishes; the cache updates from the pub/sub feed.
    let live = state.backend().store().live.clone();
    let next = live.get_state(room).await.expect("read").expect("room");
    live.put_state(&next).await.expect("write");
    let expected = live
        .get_state(room)
        .await
        .expect("read")
        .expect("room")
        .revision;
    for _ in 0..50 {
        if state
            .room_cache()
            .get(room)
            .await
            .is_some_and(|s| s.revision == expected)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        state.room_cache().get(room).await.expect("cached").revision,
        expected
    );
    state.drain();
}

#[tokio::test]
async fn control_fires_on_structural_change() {
    let room = "ticker-cache-2";
    let (state, _sock) = started_state(room).await;
    let mut rx = state.subscribe();
    ensure_started(room, state.clone());
    assert!(next_of(&mut rx, "presence:batch", 500, 10).await.is_some());
    // Wait for the cache subscriber to hold the room before publishing,
    // so the write below is seen by the running ticker.
    for _ in 0..100 {
        if state.room_cache().get(room).await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(state.room_cache().get(room).await.is_some(), "cache warm");
    // Structural bump through the store.
    let live = state.backend().store().live.clone();
    let mut next = live.get_state(room).await.expect("read").expect("room");
    next.revision = next.revision.saturating_add(1);
    next.structural_revision = 4;
    live.put_state(&next).await.expect("write");
    let control = next_of(&mut rx, "room:control", 500, 10).await;
    assert_eq!(
        control.expect("control event")["payload"]["state"]["structuralRevision"],
        4
    );
    state.drain();
}

#[tokio::test]
async fn quiet_room_releases_subscription() {
    let room = "ticker-cache-3";
    let (state, sock) = started_state(room).await;
    ensure_started(room, state.clone());
    for _ in 0..50 {
        if state.room_cache().get(room).await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(state.room_cache().get(room).await.is_some());
    assert_eq!(state.room_cache().sub_count(), 1);
    state.registry().leave_all(sock).await;
    for _ in 0..50 {
        if state.room_cache().get(room).await.is_none() && state.room_cache().sub_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        state.room_cache().get(room).await.is_none(),
        "cache evicted"
    );
    assert_eq!(state.room_cache().sub_count(), 0, "subscription released");
    assert!(state.registry().claim_ticker(room), "ticker released");
}

/// The last socket leaves and a new one joins straight away: whichever side
/// wins the race, the room ends with a running ticker.
#[tokio::test]
async fn join_after_last_leave_gets_a_running_ticker() {
    let room = "ticker-race-1";
    let (state, sock) = started_state(room).await;
    let mut rx = state.subscribe();
    ensure_started(room, state.clone());
    assert!(next_of(&mut rx, "presence:batch", 500, 10).await.is_some());

    state.registry().leave_all(sock).await;
    let late = state.registry().alloc_socket();
    state.registry().join(room, late, None).await;
    ensure_started(room, state.clone());
    assert!(
        next_of(&mut rx, "presence:batch", 500, 20).await.is_some(),
        "the late join gets a running ticker"
    );
    state.drain();
}
