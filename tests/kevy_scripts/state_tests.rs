/// kevy runs the SQL-first room claim (SYNC-186): exactly one of 16
/// concurrent registrations wins (slug unique, first claim wins).
#[tokio::test]
async fn kevy_slug_claim_race() {
    use bakasync::realtime::state::OwnerKind;
    use bakasync::storage::{RoomRegistration, RoomRegistry};

    let Some((_kevy, store)) = kevy_store().await else {
        return;
    };
    let slug = format!("race-{}-{}", std::process::id(), stamp());
    // Cleanup any leftover from a previous run (best-effort).
    let _ = store.remove_room(&slug).await;

    let mut tasks = Vec::new();
    for _ in 0..16 {
        let (s, slug) = (store.clone(), slug.clone());
        tasks.push(tokio::spawn(async move {
            s.register_room(RoomRegistration {
                slug: &slug,
                owner_id: "u1",
                owner_kind: OwnerKind::User,
                permanent: true,
                display_name: None,
                now_ms: 1,
            })
            .await
        }));
    }
    let mut wins = 0;
    for task in tasks {
        match task.await.expect("join") {
            Ok(Some(_)) => wins += 1,
            Ok(None) => {}
            Err(other) => panic!("unexpected claim error: {other:?}"),
        }
    }
    assert_eq!(wins, 1, "exactly one concurrent claim must win");
    // Cleanup.
    if let Ok(Some(state)) = store.find_room(&slug).await {
        let _ = store.remove_room(&state.id).await;
    }
}

/// kevy runs the CAS script: stale revisions lose with the current record,
/// fresh ones apply.
#[tokio::test]
async fn kevy_room_state_cas() {
    use bakasync::realtime::state::{OwnerKind, create_room_state};
    use bakasync::realtime::store::CasOutcome;
    use bakasync::storage::valkey::keys;

    let Some((_kevy, store)) = kevy_store().await else {
        return;
    };
    let room_id = format!("t05-kevy-{}", stamp());
    let mut state = create_room_state(&room_id, "u1", OwnerKind::User, 1_700_000_000_000);
    assert!(matches!(
        store
            .cas_room_state(&room_id, 0, state.clone())
            .await
            .expect("cas"),
        CasOutcome::Missing
    ));
    store.put_room_state(&state).await.expect("put");
    // SYNC-186: the persisted record holds no slug (in-memory slug is skip).
    let back = store.get_room_state(&room_id).await.expect("get").expect("present");
    assert_eq!(back.id, state.id);
    assert!(back.slug.is_empty(), "slug must not persist");
    assert_eq!(
        store.ttl(&keys::room_state(&room_id)).await.expect("ttl"),
        None
    );

    let mut stale = state.clone();
    stale.playback.paused = false;
    stale.revision = 1;
    assert!(matches!(
        store.cas_room_state(&room_id, 9, stale).await.expect("cas"),
        CasOutcome::Conflict(Some(_))
    ));
    state.playback.paused = false;
    state.revision = 1;
    assert!(matches!(
        store.cas_room_state(&room_id, 0, state).await.expect("cas"),
        CasOutcome::Applied(_)
    ));
    let back = store
        .get_room_state(&room_id)
        .await
        .expect("get back")
        .expect("present");
    assert!(!back.playback.paused);
    assert_eq!(back.revision, 1);
}

/// kevy runs room-state pub/sub: every `put_room_state`/`cas_room_state`
/// publishes on `room:{id}:state`, the subscriber sees the bump inline, and
/// oversize rooms arrive revision-only (one GET fetches the full state).
#[tokio::test]
async fn kevy_room_state_pubsub() {
    use std::time::Duration;

    use bakasync::realtime::state::{OwnerKind, create_room_state};
    use bakasync::realtime::store::{CasOutcome, decode_state_message};
    use bakasync::storage::valkey::keys;
    use futures_util::StreamExt as _;

    let Some((_kevy, store)) = kevy_store().await else {
        return;
    };
    let room_id = format!("t112-kevy-{}", stamp());
    let channel = keys::room_state(&room_id);
    let mut pubsub = store.state_pubsub().await.expect("pubsub");
    pubsub.subscribe(channel.as_str()).await.expect("subscribe");
    let mut stream = pubsub.on_message();

    let mut state = create_room_state(&room_id, "u1", OwnerKind::User, 1_700_000_000_000);
    store.put_room_state(&state).await.expect("put");
    let payload: String = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("message timeout")
        .expect("stream open")
        .get_payload()
        .expect("payload");
    let (rev, inline) = decode_state_message(&payload).expect("decode");
    assert_eq!(rev, 0);
    let inline = inline.expect("inline state");
    // SYNC-186: pub/sub carries the persisted record (no slug).
    assert_eq!(inline.id, state.id);
    assert!(inline.slug.is_empty(), "slug must not ride pub/sub");

    // A CAS bump arrives with the new revision inline.
    state.playback.paused = false;
    state.revision = 1;
    assert!(matches!(
        store
            .cas_room_state(&room_id, 0, state.clone())
            .await
            .expect("cas"),
        CasOutcome::Applied(_)
    ));
    let payload: String = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("message timeout")
        .expect("stream open")
        .get_payload()
        .expect("payload");
    let (rev, inline) = decode_state_message(&payload).expect("decode");
    assert_eq!(rev, 1);
    assert!(!inline.expect("inline state").playback.paused);

    // An oversize room arrives revision-only; one GET fetches the full state.
    let mut huge = state.clone();
    huge.revision = 2;
    let item = bakasync::realtime::PlaylistItem {
        id: "big".to_owned(),
        extra: std::collections::HashMap::from([(
            "blob".to_owned(),
            serde_json::Value::String("x".repeat(128 * 1024)),
        )]),
        ..Default::default()
    };
    huge.playlist.push(item);
    store.put_room_state(&huge).await.expect("put huge");
    let payload: String = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("message timeout")
        .expect("stream open")
        .get_payload()
        .expect("payload");
    let (rev, inline) = decode_state_message(&payload).expect("decode");
    assert_eq!(rev, 2);
    assert!(inline.is_none(), "oversize rooms publish revision only");
    assert_eq!(
        store
            .get_room_state(&room_id)
            .await
            .expect("get")
            .expect("present")
            .revision,
        2
    );
    store
        .del(&keys::room_state(&room_id))
        .await
        .expect("cleanup");
}
