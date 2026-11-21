use tower_sessions::MemoryStore;

use super::fake::{FakeMyRoomsBackend, account_in, call};
use super::*;
use crate::auth::sessions::test_session;
use crate::realtime::state::{OwnerKind, Participant, PlaylistItem, Role, create_room_state};
use crate::rest::admin_store::AdminBackend;
use serde_json::json;

#[tokio::test]
async fn anonymous_request_is_401() {
    let backend = FakeMyRoomsBackend::default();
    let (status, body) = call(backend, test_session(MemoryStore::default())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "unauthenticated");
}

#[tokio::test]
async fn owner_sees_own_rooms_only() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    let (_, other_uid) = account_in(&backend, "Bob").await;
    let mut own = create_room_state("own-room", &uid, OwnerKind::User, 2000);
    own.room_security.join_password_hash = Some("phc-hash".to_owned());
    own.room_security.default_join_role = Role::Moderator;
    own.permanent = true;
    backend.put_room(&own);
    backend.put_room(&create_room_state(
        "other-room",
        &other_uid,
        OwnerKind::User,
        3000,
    ));
    backend.put_room(&create_room_state(
        "anon-room",
        "anon-1",
        OwnerKind::Anonymous,
        4000,
    ));
    // Same owner id but anonymous-owned: never listed.
    backend.put_room(&create_room_state(
        "anon-mine",
        &uid,
        OwnerKind::Anonymous,
        5000,
    ));

    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["rooms"],
        json!([{
            "roomId": "own-room",
            "id": "own-room",
            "createdAt": 2000,
            "hasPassword": true,
            "defaultJoinRole": "moderator",
            "permanent": true,
            "currentItem": null,
            "viewerCount": 0,
        }])
    );
}

#[tokio::test]
async fn rows_carry_display_name_when_set() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    let mut named = create_room_state("named-room", &uid, OwnerKind::User, 2000);
    named.display_name = Some("Cozy Lounge".to_owned());
    named.permanent = true;
    backend.put_room(&named);
    let mut plain = create_room_state("plain-room", &uid, OwnerKind::User, 1000);
    plain.permanent = true;
    backend.put_room(&plain);

    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["rooms"],
        json!([
            {
                "roomId": "named-room",
                "id": "named-room",
                "displayName": "Cozy Lounge",
                "createdAt": 2000,
                "hasPassword": false,
                "defaultJoinRole": "guest",
                "permanent": true,
                "currentItem": null,
                "viewerCount": 0,
            },
            {
                "roomId": "plain-room",
                "id": "plain-room",
                "createdAt": 1000,
                "hasPassword": false,
                "defaultJoinRole": "guest",
                "permanent": true,
                "currentItem": null,
                "viewerCount": 0,
            },
        ])
    );
}

#[tokio::test]
async fn rows_carry_permanent() {
    use crate::realtime::slugs::generate_random_slug;
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    // SYNC-186: permanence is the stored flag only (no slug migration rule).
    let mut custom = create_room_state("my-room", &uid, OwnerKind::User, 2000);
    custom.permanent = true;
    // Random shape: the flag decides.
    let mut temp = create_room_state(&generate_random_slug(), &uid, OwnerKind::User, 1000);
    temp.permanent = false;
    backend.put_room(&custom);
    backend.put_room(&temp);
    let temp_slug = crate::realtime::state::public_slug(&temp).to_owned();

    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    let by_id = |id: &str| {
        body["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["roomId"] == id)
            .cloned()
            .expect("row present")
    };
    assert_eq!(by_id("my-room")["permanent"], json!(true));
    assert_eq!(by_id(&temp_slug)["permanent"], json!(false));
}

#[tokio::test]
async fn rows_carry_current_item_and_viewer_count() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    let mut state = create_room_state("queued-room", &uid, OwnerKind::User, 2000);
    state.playlist = vec![
        PlaylistItem {
            id: "first".to_owned(),
            name: "First video".to_owned(),
            source_kind: "remote".to_owned(),
            playback_mode: "direct".to_owned(),
            source_url: "https://cdn.example/first.mp4".to_owned(),
            playable_url: "https://cdn.example/first.mp4".to_owned(),
            ingest_status: "ready".to_owned(),
            extra: [("thumbnailUrl".to_owned(), json!("/api/thumbnails/abc123"))]
                .into_iter()
                .collect(),
        },
        PlaylistItem {
            id: "second".to_owned(),
            name: String::new(),
            source_kind: "remote".to_owned(),
            playback_mode: "direct".to_owned(),
            source_url: "https://cdn.example/second.mp4".to_owned(),
            playable_url: "https://cdn.example/second.mp4".to_owned(),
            ingest_status: "resolving".to_owned(),
            extra: Default::default(),
        },
    ];
    state.current_index = 1;
    for (user, role) in [("u-1", Role::Owner), ("u-2", Role::Guest)] {
        state
            .participants
            .insert(user.to_owned(), Participant::new(role, 2000));
    }
    backend.put_room(&state);
    backend.put_room(&create_room_state(
        "empty-room",
        &uid,
        OwnerKind::User,
        1000,
    ));
    let mut thumb = create_room_state("thumb-room", &uid, OwnerKind::User, 1500);
    thumb.playlist = vec![PlaylistItem {
        id: "only".to_owned(),
        name: "Titled".to_owned(),
        source_kind: "remote".to_owned(),
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/only.mp4".to_owned(),
        playable_url: "https://cdn.example/only.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        extra: [("thumbnailUrl".to_owned(), json!("/api/thumbnails/abc123"))]
            .into_iter()
            .collect(),
    }];
    backend.put_room(&thumb);

    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    let by_id = |id: &str| {
        body["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["roomId"] == id)
            .cloned()
            .expect("row present")
    };
    // The untitled current item falls back to its URL; the empty room has
    // no current item and no viewers.
    assert_eq!(
        by_id("queued-room")["currentItem"],
        json!({"name": "https://cdn.example/second.mp4", "thumbnailUrl": null})
    );
    assert_eq!(by_id("queued-room")["viewerCount"], json!(2));
    assert_eq!(
        by_id("thumb-room")["currentItem"],
        json!({"name": "Titled", "thumbnailUrl": "/api/thumbnails/abc123"})
    );
    assert_eq!(by_id("thumb-room")["viewerCount"], json!(0));
    assert_eq!(by_id("empty-room")["currentItem"], json!(null));
    assert_eq!(by_id("empty-room")["viewerCount"], json!(0));
}

#[tokio::test]
async fn rows_sort_newest_first() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    for (slug, at) in [("old-room", 1000), ("new-room", 3000), ("mid-room", 2000)] {
        backend.put_room(&create_room_state(slug, &uid, OwnerKind::User, at));
    }
    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    let slugs: Vec<&str> = body["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["roomId"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, vec!["new-room", "mid-room", "old-room"]);
    for row in body["rooms"].as_array().unwrap() {
        assert_eq!(row["hasPassword"], json!(false));
        assert_eq!(row["defaultJoinRole"], json!("guest"));
    }
}

#[tokio::test]
async fn list_caps_at_200_newest() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Alice").await;
    for n in 0..205 {
        backend.put_room(&create_room_state(
            &format!("room-{n:03}"),
            &uid,
            OwnerKind::User,
            n,
        ));
    }
    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    let rooms = body["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 200);
    assert_eq!(rooms[0]["roomId"], json!("room-204"));
    assert_eq!(rooms[199]["roomId"], json!("room-005"));
}

#[tokio::test]
async fn disabled_account_is_401() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Dave").await;
    AdminBackend::set_disabled(&backend.accounts, &uid, true)
        .await
        .unwrap();
    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "unauthenticated");
}
