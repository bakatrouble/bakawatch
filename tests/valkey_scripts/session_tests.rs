use super::*;

/// Valkey runs the viewer bind script (`cjson.decode` + `cjson.encode`
/// round-trip) and the room sweep script.
#[tokio::test]
async fn valkey_viewer_bind_and_room_sweep() {
    use bakawatch_media::local::viewer::{
        ValidateOutcome, issue_viewer_capability, validate_viewer_capability,
    };

    let store = bakawatch_store::test_helpers::live_store().await;
    let media = &store;
    let tag = format!("t-viewer-valkey-{}", stamp());
    let (room_a, room_b) = (format!("{tag}-a"), format!("{tag}-b"));
    let vt_a = issue_viewer_capability(media, &room_a, "u1")
        .await
        .expect("issue");
    let vt_b = issue_viewer_capability(media, &room_b, "u1")
        .await
        .expect("issue");

    assert_eq!(
        validate_viewer_capability(media, &room_a, "u1", &vt_a, "10.0.0.7")
            .await
            .expect("bind"),
        ValidateOutcome::Valid
    );
    assert_eq!(
        validate_viewer_capability(media, &room_a, "u1", &vt_a, "10.0.0.9")
            .await
            .expect("rebind"),
        ValidateOutcome::Invalid
    );
    media
        .media
        .viewer_delete_room(&room_a)
        .await
        .expect("sweep");
    assert_eq!(
        validate_viewer_capability(media, &room_a, "u1", &vt_a, "10.0.0.7")
            .await
            .expect("swept"),
        ValidateOutcome::Invalid
    );
    assert_eq!(
        validate_viewer_capability(media, &room_b, "u1", &vt_b, "10.0.0.7")
            .await
            .expect("other room"),
        ValidateOutcome::Valid
    );
    assert!(
        media
            .media
            .viewer_get(&room_a, "u1")
            .await
            .expect("read a")
            .is_none(),
        "swept room loses its capability"
    );
    assert!(
        media
            .media
            .viewer_get(&room_b, "u1")
            .await
            .expect("read b")
            .is_some(),
        "other room keeps its capability"
    );
}

/// Valkey runs both throttle scripts (read + increment-with-TTL).
#[tokio::test]
async fn valkey_login_throttle() {
    use bakawatch_auth::throttle::{check_login_throttle, record_login_failure};
    use bakawatch_store::repos::throttles::LOGIN_MAX_FAILS_PER_USER;

    let store = bakawatch_store::test_helpers::live_store().await;
    let throttles = &store;
    let tag = format!("t15-valkey-{}", stamp());

    assert!(
        check_login_throttle(throttles, "203.0.113.9", &tag)
            .await
            .unwrap()
            .allowed
    );
    for _ in 0..LOGIN_MAX_FAILS_PER_USER {
        record_login_failure(throttles, "203.0.113.9", &tag)
            .await
            .unwrap();
    }
    let denied = check_login_throttle(throttles, "203.0.113.9", &tag)
        .await
        .unwrap();
    assert!(!denied.allowed, "per-user cap must deny");
}

/// Valkey runs the session write/save scripts and the delete script (nested
/// `cjson.decode`), plus the one-trip revoke sweep.
#[tokio::test]
async fn valkey_session_delete_and_revoke() {
    use std::collections::HashMap;

    use time::OffsetDateTime;
    use tower_sessions::SessionStore as _;
    use tower_sessions::session::{Id, Record};

    use bakawatch_auth::session::SESSION_TTL_DAYS;
    use bakawatch_auth::session::store::ValkeySessionStore;

    let store = bakawatch_store::test_helpers::live_store().await;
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
        store
            .admin
            .revoke_sessions_fast(&uid)
            .await
            .expect("revoke"),
        1
    );
    assert!(vstore.load(&ids[1]).await.expect("load").is_none());
    assert_eq!(
        store.accounts.live_session_ids(&uid).await.expect("index"),
        Vec::<String>::new()
    );
}

/// Valkey runs both index-sweep scripts (previews + local media with nested
/// `cjson.decode`); the delete-room flow itself stays Valkey-only pending
/// Valkey validation of the `remove_from_index` script.
#[tokio::test]
async fn valkey_take_room_previews_and_media() {
    use bakawatch_realtime::playlist::preview::save_preview;
    use bakawatch_schema::shared::playlist::preview::PreviewRecord;
    use bakawatch_store::repos::media::LocalMediaMeta;

    let store = bakawatch_store::test_helpers::live_store().await;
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
                total_count: 0,
            },
        )
        .await
        .expect("save preview");
    }
    let swept = store.live.take_room_previews(&room_a).await.expect("sweep");
    assert_eq!(swept, vec![format!("pv-a-{tag}")]);
    assert!(
        store
            .live
            .preview_record(&format!("pv-b-{tag}"))
            .await
            .expect("read b")
            .is_some(),
        "other room keeps its preview"
    );

    for (room, id) in [
        (&room_a, format!("m-a-{tag}")),
        (&room_b, format!("m-b-{tag}")),
    ] {
        store
            .media
            .meta_put(&LocalMediaMeta {
                id: id.clone(),
                room_id: room.clone(),
                owner_user_id: "owner-1".to_owned(),
                name: String::new(),
                size_bytes: None,
                content_type: None,
                ready: true,
            })
            .await
            .expect("meta");
        store
            .media
            .owner_add(room, "owner-1", &id)
            .await
            .expect("owner");
        store
            .media
            .block_put(&id, 0, &[1, 2, 3])
            .await
            .expect("block");
    }
    let swept = store.live.take_room_media(&room_a).await.expect("sweep");
    assert_eq!(swept, vec![format!("m-a-{tag}")]);
    let gone = format!("m-a-{tag}");
    assert!(
        store.media.meta_get(&gone).await.expect("meta a").is_none(),
        "swept meta must be gone"
    );
    assert!(
        store
            .media
            .block_get(&gone, 0)
            .await
            .expect("block a")
            .is_none(),
        "swept block must be gone"
    );
    assert!(
        store
            .media
            .meta_get(&format!("m-b-{tag}"))
            .await
            .expect("meta b")
            .is_some(),
        "other room keeps its media"
    );
}
