use super::*;

/// Valkey runs the slug claim/release scripts: exactly one of 16 concurrent
/// claims wins, and release frees the slug for re-claim.
#[tokio::test]
async fn valkey_slug_claim_race() {
    use bakawatch_realtime::room::lifecycle::slugs::{
        SlugError, claim_custom_slug, claim_random_slug,
    };
    use bakawatch_schema::room::create_room_state;
    use bakawatch_store::slugs::is_valid_slug;

    let store = bakawatch_store::test_helpers::live_store().await;
    let live = store;
    let slug = format!("race-{}-{}", std::process::id(), stamp());
    live.live.release_claim(&slug).await.expect("pre-clean");

    let valid = serde_json::to_string(&create_room_state(
        &slug,
        "u1",
        bakawatch_schema::room::OwnerKind::User,
        1,
    ))
    .expect("state serializes");
    let mut tasks = Vec::new();
    for _ in 0..16 {
        let (s, id, json) = (live.clone(), slug.clone(), valid.clone());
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

    let random = claim_random_slug(&live, |candidate| {
        Ok(serde_json::to_string(&create_room_state(
            candidate,
            "u1",
            bakawatch_schema::room::OwnerKind::User,
            1,
        ))
        .expect("state serializes"))
    })
    .await
    .expect("random claim");
    assert!(is_valid_slug(&random));
    live.live
        .release_claim(&random)
        .await
        .expect("release random");
    // Release frees the slug: a re-claim wins with the new value.
    live.live.release_claim(&slug).await.expect("cleanup");
    claim_custom_slug(&live, &slug, &valid)
        .await
        .expect("re-claim");
    live.live.release_claim(&slug).await.expect("cleanup");
}

/// Valkey runs the CAS script: stale revisions lose with the current record,
/// fresh ones apply.
#[tokio::test]
async fn valkey_room_state_cas() {
    use bakawatch_schema::room::create_room_state;
    use bakawatch_schema::room::{OwnerKind, RoomState};
    use bakawatch_store::room_state::CasOutcome;

    let store = bakawatch_store::test_helpers::live_store().await;
    let live = &store.live;
    let room_id = format!("t05-valkey-{}", stamp());
    let mut state = create_room_state(&room_id, "u1", OwnerKind::User, 1_700_000_000_000);
    assert!(matches!(
        live.cas_state(&room_id, 0, state.clone())
            .await
            .expect("cas"),
        CasOutcome::Missing
    ));
    live.put_state(&state).await.expect("put");
    let stored = live
        .get_state(&room_id)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(stored.revision, 1, "the write bumps the stored revision");
    assert_eq!(
        RoomState {
            revision: 1,
            ..state.clone()
        },
        stored
    );

    let mut outdated = state.clone();
    outdated.playback.paused = false;
    outdated.revision = 1;
    assert!(matches!(
        live.cas_state(&room_id, 9, outdated).await.expect("cas"),
        CasOutcome::Conflict(Some(_))
    ));
    state.playback.paused = false;
    state.revision = 1;
    assert!(matches!(
        live.cas_state(&room_id, 1, state).await.expect("cas"),
        CasOutcome::Applied(_)
    ));
}

/// Valkey runs room-state pub/sub: every `put_state`/`cas_state`
/// publishes on `room:{id}:state`, the subscriber sees the bump inline, and
/// oversize rooms arrive revision-only (one GET fetches the full state).
#[tokio::test]
async fn valkey_room_state_pubsub() {
    use std::time::Duration;

    use bakawatch_realtime::room::store::decode_state_message;
    use bakawatch_schema::room::create_room_state;
    use bakawatch_schema::room::{OwnerKind, RoomState};
    use bakawatch_store::room_state::CasOutcome;
    use futures_util::StreamExt as _;

    let store = bakawatch_store::test_helpers::live_store().await;
    let live = &store.live;
    let room_id = format!("t112-valkey-{}", stamp());
    let mut pubsub = live
        .subscribe_room_state(&room_id)
        .await
        .expect("subscribe");
    let mut stream = pubsub.on_message();

    let mut state = create_room_state(&room_id, "u1", OwnerKind::User, 1_700_000_000_000);
    live.put_state(&state).await.expect("put");
    let payload: String = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("message timeout")
        .expect("stream open")
        .get_payload()
        .expect("payload");
    let (rev, inline) = decode_state_message(&payload).expect("decode");
    assert_eq!(rev, 1, "first write publishes revision 1");
    let inline = inline.expect("inline state");
    assert_eq!(inline.revision, 1);
    assert_eq!(
        RoomState {
            revision: 1,
            ..state.clone()
        },
        inline
    );

    // A CAS bump arrives with the new revision inline.
    state.playback.paused = false;
    state.revision = 1;
    assert!(matches!(
        live.cas_state(&room_id, 1, state.clone())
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
    assert_eq!(rev, 2, "the CAS write publishes the next revision");
    assert!(!inline.expect("inline state").playback.paused);

    // An oversize room arrives revision-only; one GET fetches the full state.
    let mut huge = state.clone();
    huge.revision = 2;
    let item = bakawatch_schema::room::PlaylistItem {
        id: "big".to_owned(),
        extra: std::collections::HashMap::from([(
            "blob".to_owned(),
            serde_json::Value::String("x".repeat(128 * 1024)),
        )]),
        ..Default::default()
    };
    huge.playlist.push(item);
    live.put_state(&huge).await.expect("put huge");
    let payload: String = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("message timeout")
        .expect("stream open")
        .get_payload()
        .expect("payload");
    let (rev, inline) = decode_state_message(&payload).expect("decode");
    assert_eq!(rev, 3, "each write publishes the next revision");
    assert!(inline.is_none(), "oversize rooms publish revision only");
    assert_eq!(
        live.get_state(&room_id)
            .await
            .expect("get")
            .expect("present")
            .revision,
        3
    );
}
