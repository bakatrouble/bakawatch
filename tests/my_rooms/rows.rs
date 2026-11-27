//! Row content and ordering: ownership filtering, display names, the
//! permanent flag, current-item/viewer counts, newest-first sorting, and
//! the 200-row cap.

use axum::http::StatusCode;
use bakawatch_schema::instant::from_unix_millis;
use serde_json::json;

use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, PlaylistItem, Role};

use super::helpers::{account_in, call};
use super::helpers::{put_room, stores};

#[tokio::test]
async fn owner_sees_own_rooms_only() {
    let store = stores().await;
    let (session, uid) = account_in(&store, "Alice").await;
    let (_, other_uid) = account_in(&store, "Bob").await;
    let mut own = create_room_state("own-room", &uid, OwnerKind::User, 2000);
    own.room_security.join_password_hash = Some("phc-hash".to_owned());
    own.room_security.default_join_role = Role::Moderator;
    put_room(&store, &own).await;
    put_room(
        &store,
        &create_room_state("other-room", &other_uid, OwnerKind::User, 3000),
    )
    .await;
    put_room(
        &store,
        &create_room_state("anon-room", "anon-1", OwnerKind::Anonymous, 4000),
    )
    .await;
    // An anonymous owner is never the account that lists: never listed.
    put_room(
        &store,
        &create_room_state("anon-mine", "anon-2", OwnerKind::Anonymous, 5000),
    )
    .await;

    let (status, body) = call(store, session).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["rooms"],
        json!([{
            "roomId": "own-room",
            "createdAt": "1970-01-01T00:00:02Z",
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
    let store = stores().await;
    let (session, uid) = account_in(&store, "Alice").await;
    let mut named = create_room_state("named-room", &uid, OwnerKind::User, 2000);
    named.display_name = Some("Cozy Lounge".to_owned());
    put_room(&store, &named).await;
    put_room(
        &store,
        &create_room_state("plain-room", &uid, OwnerKind::User, 1000),
    )
    .await;

    let (status, body) = call(store, session).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["rooms"],
        json!([
            {
                "roomId": "named-room",
                "displayName": "Cozy Lounge",
                "createdAt": "1970-01-01T00:00:02Z",
                "hasPassword": false,
                "defaultJoinRole": "guest",
                "permanent": true,
                "currentItem": null,
                "viewerCount": 0,
            },
            {
                "roomId": "plain-room",
                "createdAt": "1970-01-01T00:00:01Z",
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
    use bakawatch_store::repos::rooms::generate_random_slug;
    let store = stores().await;
    let (session, uid) = account_in(&store, "Alice").await;
    // Custom slug: permanent even without the flag (migration rule).
    let custom = create_room_state("my-room", &uid, OwnerKind::User, 2000);
    // Random shape: the flag decides.
    let mut temp = create_room_state(&generate_random_slug(), &uid, OwnerKind::User, 1000);
    temp.permanent = false;
    put_room(&store, &custom).await;
    put_room(&store, &temp).await;
    let temp_id = temp.room_id.clone();

    let (status, body) = call(store, session).await;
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
    let store = stores().await;
    let (session, uid) = account_in(&store, "Alice").await;
    let mut state = create_room_state("queued-room", &uid, OwnerKind::User, 2000);
    state.playlist = vec![
        PlaylistItem {
            sponsor_segments: Vec::new(),
            chapters: Vec::new(),
            id: "second".to_owned(),
            name: String::new(),
            source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
            playback_mode: "direct".to_owned(),
            source_url: "https://cdn.example/second.mp4".to_owned(),
            playable_url: "https://cdn.example/second.mp4".to_owned(),
            ingest_status: "resolving".to_owned(),
            ..Default::default()
        },
        PlaylistItem {
            sponsor_segments: Vec::new(),
            chapters: Vec::new(),
            id: "first".to_owned(),
            name: "First video".to_owned(),
            source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
            playback_mode: "direct".to_owned(),
            source_url: "https://cdn.example/first.mp4".to_owned(),
            playable_url: "https://cdn.example/first.mp4".to_owned(),
            ingest_status: "ready".to_owned(),
            thumbnail_url: Some("/api/thumbnails/abc123".to_owned()),
            ..Default::default()
        },
    ];
    for (user, role) in [("u-1", Role::Owner), ("u-2", Role::Guest)] {
        state.participants.insert(
            user.to_owned(),
            Participant::new(role, from_unix_millis(2000)),
        );
    }
    put_room(&store, &state).await;
    put_room(
        &store,
        &create_room_state("empty-room", &uid, OwnerKind::User, 1000),
    )
    .await;
    let mut thumb = create_room_state("thumb-room", &uid, OwnerKind::User, 1500);
    thumb.playlist = vec![PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: "only".to_owned(),
        name: "Titled".to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/only.mp4".to_owned(),
        playable_url: "https://cdn.example/only.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        thumbnail_url: Some("/api/thumbnails/abc123".to_owned()),
        ..Default::default()
    }];
    put_room(&store, &thumb).await;

    let (status, body) = call(store, session).await;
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
    // The head is the current item: the untitled one falls back to its URL;
    // the empty room has no current item and no viewers.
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
    let store = stores().await;
    let (session, uid) = account_in(&store, "Alice").await;
    for (slug, at) in [("old-room", 1000), ("new-room", 3000), ("mid-room", 2000)] {
        put_room(&store, &create_room_state(slug, &uid, OwnerKind::User, at)).await;
    }
    let (status, body) = call(store, session).await;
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
    let store = stores().await;
    let (session, uid) = account_in(&store, "Alice").await;
    for n in 0..205 {
        put_room(
            &store,
            &create_room_state(&format!("room-{n:03}"), &uid, OwnerKind::User, n),
        )
        .await;
    }
    let (status, body) = call(store, session).await;
    assert_eq!(status, StatusCode::OK);
    let rooms = body["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 200);
    assert_eq!(rooms[0]["roomId"], json!("room-204"));
    assert_eq!(rooms[199]["roomId"], json!("room-005"));
}
