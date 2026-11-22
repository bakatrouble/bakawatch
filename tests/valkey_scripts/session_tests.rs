use super::*;

/// Valkey runs the viewer bind script (`cjson.decode` + `cjson.encode`
/// round-trip) and the room sweep script.
#[tokio::test]
async fn valkey_viewer_bind_and_room_sweep() {
    use bakasync_media::local::viewer::{
        ValidateOutcome, invalidate_room_viewers, issue_viewer_capability,
        validate_viewer_capability,
    };
    use bakasync_store::valkey::keys;

    let valkey = bakasync_store::test_helpers::live_valkey().await;
    let store = valkey.store.clone();
    let tag = format!("t-viewer-valkey-{}", stamp());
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
    assert_eq!(
        store
            .smembers(&keys::viewer_room_members(&room_a))
            .await
            .expect("index a"),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        store
            .smembers(&keys::viewer_room_members(&room_b))
            .await
            .expect("index b"),
        vec!["u1".to_owned()]
    );
}

/// Valkey runs both throttle scripts (read + increment-with-TTL).
#[tokio::test]
async fn valkey_login_throttle() {
    use bakasync_api::login_throttle::{check_login_throttle, record_login_failure};
    use bakasync_store::throttle::{LOGIN_MAX_FAILS_PER_USER, login_throttle_keys};

    let valkey = bakasync_store::test_helpers::live_valkey().await;
    let store = valkey.store.clone();
    let tag = format!("t15-valkey-{}", stamp());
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

/// Valkey runs the session write/save scripts and the delete script (nested
/// `cjson.decode`), plus the one-trip revoke sweep.
#[tokio::test]
async fn valkey_session_delete_and_revoke() {
    use std::collections::HashMap;

    use time::OffsetDateTime;
    use tower_sessions::SessionStore as _;
    use tower_sessions::session::{Id, Record};

    use bakasync_api::session::layer::SESSION_TTL_DAYS;
    use bakasync_api::session::store::ValkeySessionStore;
    use bakasync_store::admin::AdminBackend as _;
    use bakasync_store::valkey::keys::user_sessions as user_sessions_key;

    let valkey = bakasync_store::test_helpers::live_valkey().await;
    let store = valkey.store.clone();
    let uid = format!("revoke-valkey-{}", stamp());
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
    assert_eq!(
        store
            .smembers(&user_sessions_key(&uid))
            .await
            .expect("index"),
        [] as [std::string::String; 0]
    );
}

/// Valkey runs both index-sweep scripts (previews + local media with nested
/// `cjson.decode`); the delete-room flow itself stays Valkey-only pending
/// Valkey validation of the `remove_from_index` script.
#[tokio::test]
async fn valkey_take_room_previews_and_media() {
    use bakasync_media::local::{BlockCache as _, LocalMediaMeta, MediaMetaStore as _};
    use bakasync_realtime::delete_store::DeleteStore as _;
    use bakasync_realtime::playlist_preview::{PreviewRecord, save_preview};
    use bakasync_store::valkey::keys;

    let valkey = bakasync_store::test_helpers::live_valkey().await;
    let store = valkey.store.clone();
    let tag = format!("t25-valkey-{}", stamp());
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
    assert_eq!(
        store
            .smembers(&keys::playlist_room_previews(&room_b))
            .await
            .expect("index b")
            .len(),
        1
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
    assert_eq!(
        store
            .smembers(&keys::local_media_room_ids(&room_b))
            .await
            .expect("index b")
            .len(),
        1
    );
}
