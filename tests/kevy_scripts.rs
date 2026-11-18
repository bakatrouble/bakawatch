//! Script tests against kevy (SYNC-98), the test-only in-process
//! Redis-compatible server.
//!
//! Each test spawns kevy on a free port (`KEVY_BIN`, default `kevy` on
//! `PATH`) and kills it by PID on drop. Ignored by default: run with
//! `KEVY_BIN=/home/user/.cargo/bin/kevy cargo test --test kevy_scripts -- --include-ignored`.
//! When the binary is absent the tests print a SKIP line and pass, so
//! plain `cargo test` stays green without kevy.
//!
//! NOT covered here (kevy gap, reported in SYNC-98): the `delete_room`
//! live tests stay Valkey-only until kevy is validated for the
//! `remove_from_index` SREM script.

mod support;

use bakasync::store::Store;

fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos()
}

async fn kevy_store() -> Option<(support::KevyServer, Store)> {
    let server = support::KevyServer::try_start()?;
    let store = Store::connect(&server.url())
        .await
        .expect("connect to kevy");
    assert!(store.is_healthy().await, "kevy PING must succeed");
    Some((server, store))
}

/// kevy runs the slug claim/release scripts: exactly one of 16 concurrent
/// claims wins, and release frees the slug for re-claim.
#[tokio::test]
async fn kevy_slug_claim_race() {
    use bakasync::realtime::slugs::{
        SlugError, claim_custom_slug, claim_random_slug, is_valid_slug, release_slug,
    };

    let Some((_kevy, store)) = kevy_store().await else {
        return;
    };
    let slug = format!("race-{}-{}", std::process::id(), stamp());
    release_slug(&store, &slug).await.expect("pre-clean");

    let mut tasks = Vec::new();
    for _ in 0..16 {
        let (s, id) = (store.clone(), slug.clone());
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

    let random = claim_random_slug(&store, |_| r#"{"random":true}"#.to_owned())
        .await
        .expect("random claim");
    assert!(is_valid_slug(&random));
    release_slug(&store, &random).await.expect("release random");
    // Release frees the slug: a re-claim wins with the new value.
    release_slug(&store, &slug).await.expect("cleanup");
    claim_custom_slug(&store, &slug, r#"{"v":3}"#)
        .await
        .expect("re-claim");
    release_slug(&store, &slug).await.expect("cleanup");
}

/// kevy runs the CAS script: stale revisions lose with the current record,
/// fresh ones apply.
#[tokio::test]
async fn kevy_room_state_cas() {
    use bakasync::realtime::state::{OwnerKind, create_room_state};
    use bakasync::realtime::store::CasOutcome;
    use bakasync::store::keys;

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
    assert_eq!(
        store.get_room_state(&room_id).await.expect("get"),
        Some(state.clone())
    );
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
    use bakasync::store::keys;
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
    assert_eq!(inline.expect("inline state"), state);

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

/// kevy runs the viewer bind script (`cjson.decode` + `cjson.encode`
/// round-trip) and the room sweep script.
#[tokio::test]
async fn kevy_viewer_bind_and_room_sweep() {
    use bakasync::media::local::viewer::{
        ValidateOutcome, invalidate_room_viewers, issue_viewer_capability,
        validate_viewer_capability,
    };
    use bakasync::store::keys;

    let Some((_kevy, store)) = kevy_store().await else {
        return;
    };
    let tag = format!("t-viewer-kevy-{}", stamp());
    let (room_a, room_b) = (format!("{tag}-a"), format!("{tag}-b"));
    let vt_a = issue_viewer_capability(&store, &room_a, "u1")
        .await
        .expect("issue");
    let vt_b = issue_viewer_capability(&store, &room_b, "u1")
        .await
        .expect("issue");

    assert_eq!(
        validate_viewer_capability(&store, &room_a, "u1", &vt_a, "10.0.0.7")
            .await
            .expect("bind"),
        ValidateOutcome::Valid
    );
    assert_eq!(
        validate_viewer_capability(&store, &room_a, "u1", &vt_a, "10.0.0.9")
            .await
            .expect("rebind"),
        ValidateOutcome::Invalid
    );
    invalidate_room_viewers(&store, &room_a)
        .await
        .expect("sweep");
    assert_eq!(
        validate_viewer_capability(&store, &room_a, "u1", &vt_a, "10.0.0.7")
            .await
            .expect("swept"),
        ValidateOutcome::Invalid
    );
    assert_eq!(
        validate_viewer_capability(&store, &room_b, "u1", &vt_b, "10.0.0.7")
            .await
            .expect("other room"),
        ValidateOutcome::Valid
    );
    assert!(
        store
            .smembers(&keys::viewer_room_members(&room_a))
            .await
            .expect("index a")
            .is_empty()
    );
    assert_eq!(
        store
            .smembers(&keys::viewer_room_members(&room_b))
            .await
            .expect("index b"),
        vec!["u1".to_owned()]
    );
}

/// kevy runs both throttle scripts (read + increment-with-TTL).
#[tokio::test]
async fn kevy_login_throttle() {
    use bakasync::ratelimit::throttle::{
        LOGIN_MAX_FAILS_PER_USER, check_login_throttle, login_throttle_keys, record_login_failure,
    };

    let Some((_kevy, store)) = kevy_store().await else {
        return;
    };
    let tag = format!("t15-kevy-{}", stamp());
    let (ip_key, user_key) = login_throttle_keys("203.0.113.9", &tag);
    store.del(&ip_key).await.unwrap();
    store.del(&user_key).await.unwrap();

    assert!(
        check_login_throttle(&store, "203.0.113.9", &tag)
            .await
            .unwrap()
            .allowed
    );
    for _ in 0..LOGIN_MAX_FAILS_PER_USER {
        record_login_failure(&store, "203.0.113.9", &tag)
            .await
            .unwrap();
    }
    let denied = check_login_throttle(&store, "203.0.113.9", &tag)
        .await
        .unwrap();
    assert!(!denied.allowed, "per-user cap must deny");
    store.del(&ip_key).await.unwrap();
    store.del(&user_key).await.unwrap();
}

/// kevy runs the session write/save scripts and the delete script (nested
/// `cjson.decode`), plus the one-trip revoke sweep.
#[tokio::test]
async fn kevy_session_delete_and_revoke() {
    use std::collections::HashMap;

    use time::OffsetDateTime;
    use tower_sessions::SessionStore as _;
    use tower_sessions::session::{Id, Record};

    use bakasync::auth::sessions::{SESSION_TTL_DAYS, ValkeySessionStore, user_sessions_key};
    use bakasync::routes::admin_store::AdminBackend as _;

    let Some((_kevy, store)) = kevy_store().await else {
        return;
    };
    let uid = format!("revoke-kevy-{}", stamp());
    let vstore = ValkeySessionStore::new(store.clone());
    let mut ids = Vec::new();
    for _ in 0..2 {
        let mut data = HashMap::new();
        data.insert("uid".to_owned(), serde_json::Value::String(uid.clone()));
        let record = Record {
            id: Id::default(),
            data,
            expiry_date: OffsetDateTime::now_utc() + time::Duration::days(SESSION_TTL_DAYS),
        };
        vstore.save(&record).await.expect("save");
        ids.push(record.id);
    }
    // One record deletes cleanly through the Lua delete script.
    vstore.delete(&ids[0]).await.expect("delete");
    assert!(vstore.load(&ids[0]).await.expect("load").is_none());
    assert!(vstore.load(&ids[1]).await.expect("load").is_some());
    // The revoke sweep takes the rest plus the index.
    assert_eq!(
        store.revoke_sessions_fast(&uid).await.expect("revoke"),
        Some(1)
    );
    assert!(vstore.load(&ids[1]).await.expect("load").is_none());
    assert!(
        store
            .smembers(&user_sessions_key(&uid))
            .await
            .expect("index")
            .is_empty()
    );
}

/// kevy runs both index-sweep scripts (previews + local media with nested
/// `cjson.decode`); the delete-room flow itself stays Valkey-only pending
/// kevy validation of the `remove_from_index` script.
#[tokio::test]
async fn kevy_take_room_previews_and_media() {
    use bakasync::media::local::{BlockCache as _, LocalMediaMeta, MediaMetaStore as _};
    use bakasync::realtime::delete_store::DeleteStore as _;
    use bakasync::realtime::playlist_preview::{PreviewRecord, save_preview};
    use bakasync::store::keys;

    let Some((_kevy, store)) = kevy_store().await else {
        return;
    };
    let tag = format!("t25-kevy-{}", stamp());
    let (room_a, room_b) = (format!("{tag}-a"), format!("{tag}-b"));

    for (room, pid) in [(&room_a, "pv-a"), (&room_b, "pv-b")] {
        save_preview(
            &store,
            &PreviewRecord {
                preview_id: format!("{pid}-{tag}"),
                room_id: room.clone(),
                caller_id: "owner-1".to_owned(),
                entries: vec![],
                truncated: false,
            },
        )
        .await
        .expect("save preview");
    }
    let swept = store.take_room_previews(&room_a).await.expect("sweep");
    assert_eq!(swept, vec![format!("pv-a-{tag}")]);
    assert!(
        store
            .smembers(&keys::playlist_room_previews(&room_b))
            .await
            .expect("index b")
            .len()
            == 1
    );

    for (room, id) in [
        (&room_a, format!("m-a-{tag}")),
        (&room_b, format!("m-b-{tag}")),
    ] {
        store
            .meta_put(&LocalMediaMeta {
                id: id.clone(),
                room_id: room.clone(),
                owner_user_id: "owner-1".to_owned(),
                name: String::new(),
                size_bytes: None,
                content_type: None,
                ready: true,
                abr: None,
            })
            .await
            .expect("meta");
        store.owner_add(room, "owner-1", &id).await.expect("owner");
        store.block_put(&id, 0, &[1, 2, 3]).await.expect("block");
    }
    let swept = store.take_room_media(&room_a).await.expect("sweep");
    assert_eq!(swept, vec![format!("m-a-{tag}")]);
    for key in [
        keys::local_media(&format!("m-a-{tag}")),
        keys::local_media_blocks(&format!("m-a-{tag}")),
        keys::local_media_block(&format!("m-a-{tag}"), 0),
        keys::local_media_room_ids(&room_a),
    ] {
        assert!(
            store.get(&key).await.expect("get").is_none(),
            "{key} must be gone"
        );
    }
    assert!(
        store
            .smembers(&keys::local_media_room_ids(&room_b))
            .await
            .expect("index b")
            .len()
            == 1
    );
}
