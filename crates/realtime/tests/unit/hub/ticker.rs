use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::hub::ticker::*;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_schema::shared::RoomControlPayload;
use bakawatch_schema::ws::ServerMessage;
use std::time::Duration;

fn sample(room: &str, revision: u64) -> bakawatch_schema::room::RoomState {
    let mut state = create_room_state(room, "u1", OwnerKind::User, 1_700_000_000_000);
    state.revision = revision;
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
        .put_state(&sample(room, 5))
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
) -> Option<ServerMessage> {
    for _ in 0..tries {
        match tokio::time::timeout(Duration::from_millis(timeout_each_ms), rx.recv()).await {
            Ok(Ok(ev)) if ev.value.message_type() == want => return Some(ev.value),
            _ => {}
        }
    }
    None
}

/// The structure `revision` of a `room:control` event.
fn control_revision(event: &ServerMessage) -> u64 {
    match event {
        ServerMessage::RoomControl(control) => match &control.payload {
            RoomControlPayload::Structure(structure) => structure.state.revision,
            RoomControlPayload::Playback(_) => panic!("expected the structure shape"),
        },
        other => panic!("expected room:control, got {other:?}"),
    }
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
async fn control_fires_on_playlist_change() {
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
    // A playlist change through the store.
    let live = state.backend().store().live.clone();
    let mut next = live.get_state(room).await.expect("read").expect("room");
    next.revision = next.revision.saturating_add(1);
    next.playlist.push(bakawatch_schema::room::PlaylistItem {
        id: "t1".to_owned(),
        ..Default::default()
    });
    live.put_state(&next).await.expect("write");
    let control = next_of(&mut rx, "room:control", 500, 10).await;
    assert_eq!(
        control_revision(&control.expect("control event")),
        next.revision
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
    state.registry().leave_all(sock).await;
    for _ in 0..50 {
        if state.room_cache().get(room).await.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        state.room_cache().get(room).await.is_none(),
        "cache evicted"
    );
    // A released subscription no longer feeds the cache: a newer write to
    // the room must not repopulate it.
    let live = state.backend().store().live.clone();
    let mut next = live.get_state(room).await.expect("read").expect("room");
    next.revision = next.revision.saturating_add(1);
    live.put_state(&next).await.expect("write");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        state.room_cache().get(room).await.is_none(),
        "subscription released"
    );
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

/// A commit that moves only the live revision (presence, a seek probe) is not
/// a playlist change: the ticker publishes no `room:control` for it.
#[tokio::test]
async fn revision_only_commit_emits_no_control() {
    let room = "ticker-cache-4";
    let (state, _sock) = started_state(room).await;
    let mut rx = state.subscribe();
    ensure_started(room, state.clone());
    assert!(next_of(&mut rx, "presence:batch", 500, 10).await.is_some());
    for _ in 0..100 {
        if state.room_cache().get(room).await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let live = state.backend().store().live.clone();
    let mut next = live.get_state(room).await.expect("read").expect("room");
    next.revision = next.revision.saturating_add(1);
    next.playback.paused = true;
    live.put_state(&next).await.expect("write");
    let control = next_of(&mut rx, "room:control", 300, 5).await;
    assert!(
        control.is_none(),
        "a revision-only commit emitted a structure frame"
    );
    state.drain();
}

/// A playback change the ticker makes itself (a buffering wait ending, a
/// SponsorBlock skip) moves the generation: the ticker announces it.
#[tokio::test]
async fn control_fires_on_a_generation_change() {
    let room = "ticker-cache-5";
    let (state, _sock) = started_state(room).await;
    let mut rx = state.subscribe();
    ensure_started(room, state.clone());
    assert!(next_of(&mut rx, "presence:batch", 500, 10).await.is_some());
    for _ in 0..100 {
        if state.room_cache().get(room).await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let live = state.backend().store().live.clone();
    let mut next = live.get_state(room).await.expect("read").expect("room");
    next.revision = next.revision.saturating_add(1);
    next.generation = next.generation.saturating_add(1);
    live.put_state(&next).await.expect("write");
    let control = next_of(&mut rx, "room:control", 500, 10).await;
    assert_eq!(
        control_revision(&control.expect("control event")),
        next.revision
    );
    state.drain();
}
