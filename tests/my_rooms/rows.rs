//! Row content and ordering: ownership filtering, display names, the
//! permanent flag, current-item/viewer counts, newest-first sorting, and
//! the 200-row cap.

use axum::http::StatusCode;
use serde_json::json;

use bakasync_domain::state::{OwnerKind, Participant, PlaylistItem, Role, create_room_state};

use super::helpers::{account_in, call};
use super::helpers::{put_room, stores};

#[tokio::test]
async fn owner_sees_own_rooms_only() {
    let (valkey, backend) = stores().await;
    let (session, uid) = account_in(&backend, "Alice").await;
    let (_, other_uid) = account_in(&backend, "Bob").await;
    let mut own = create_room_state("own-room", &uid, OwnerKind::User, 2000);
    own.room_security.join_password_hash = Some("phc-hash".to_owned());
    own.room_security.default_join_role = Role::Moderator;
    put_room(&valkey, &backend, &own).await;
    put_room(
        &valkey,
        &backend,
        &create_room_state("other-room", &other_uid, OwnerKind::User, 3000),
    )
    .await;
    put_room(
        &valkey,
        &backend,
        &create_room_state("anon-room", "anon-1", OwnerKind::Anonymous, 4000),
    )
    .await;
    // Same owner id but anonymous-owned: never listed.
    put_room(
        &valkey,
        &backend,
        &create_room_state("anon-mine", &uid, OwnerKind::Anonymous, 5000),
    )
    .await;

    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["rooms"],
        json!([{
            "roomId": "own-room",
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
    let (valkey, backend) = stores().await;
    let (session, uid) = account_in(&backend, "Alice").await;
    let mut named = create_room_state("named-room", &uid, OwnerKind::User, 2000);
    named.display_name = Some("Cozy Lounge".to_owned());
    put_room(&valkey, &backend, &named).await;
    put_room(
        &valkey,
        &backend,
        &create_room_state("plain-room", &uid, OwnerKind::User, 1000),
    )
    .await;

    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["rooms"],
        json!([
            {
                "roomId": "named-room",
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
    use bakasync_domain::slugs::generate_random_slug;
    let (valkey, backend) = stores().await;
    let (session, uid) = account_in(&backend, "Alice").await;
    // Custom slug: permanent even without the flag (migration rule).
    let custom = create_room_state("my-room", &uid, OwnerKind::User, 2000);
    // Random shape: the flag decides.
    let mut temp = create_room_state(&generate_random_slug(), &uid, OwnerKind::User, 1000);
    temp.permanent = false;
    put_room(&valkey, &backend, &custom).await;
    put_room(&valkey, &backend, &temp).await;
    let temp_id = temp.room_id.clone();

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
    assert_eq!(by_id(&temp_id)["permanent"], json!(false));
}

#[tokio::test]
async fn rows_carry_current_item_and_viewer_count() {
    let (valkey, backend) = stores().await;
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
            extra: std::collections::HashMap::default(),
        },
    ];
    state.current_index = 1;
    for (user, role) in [("u-1", Role::Owner), ("u-2", Role::Guest)] {
        state
            .participants
            .insert(user.to_owned(), Participant::new(role, 2000));
    }
    put_room(&valkey, &backend, &state).await;
    put_room(
        &valkey,
        &backend,
        &create_room_state("empty-room", &uid, OwnerKind::User, 1000),
    )
    .await;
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
    put_room(&valkey, &backend, &thumb).await;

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
    let (valkey, backend) = stores().await;
    let (session, uid) = account_in(&backend, "Alice").await;
    for (slug, at) in [("old-room", 1000), ("new-room", 3000), ("mid-room", 2000)] {
        put_room(
            &valkey,
            &backend,
            &create_room_state(slug, &uid, OwnerKind::User, at),
        )
        .await;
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
    let (valkey, backend) = stores().await;
    let (session, uid) = account_in(&backend, "Alice").await;
    for n in 0..205 {
        put_room(
            &valkey,
            &backend,
            &create_room_state(&format!("room-{n:03}"), &uid, OwnerKind::User, n),
        )
        .await;
    }
    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::OK);
    let rooms = body["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 200);
    assert_eq!(rooms[0]["roomId"], json!("room-204"));
    assert_eq!(rooms[199]["roomId"], json!("room-005"));
}
