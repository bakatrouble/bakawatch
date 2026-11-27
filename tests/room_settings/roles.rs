//! Guest and moderator limits: guests change nothing, moderators may only
//! change the display name.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakawatch_schema::room::rules::state::add_participant;
use bakawatch_schema::room::{Participant, Role};

use super::helpers::*;
use bakawatch_store::test_helpers::live_store;

#[tokio::test]
async fn guest_cannot_change_any_field() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (_owner_cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (guest_cookie, _) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room(&owner_uid)).await;

    for body in [
        json!({ "joinPassword": "nope" }),
        json!({ "joinPassword": null }),
        json!({ "defaultRole": "moderator" }),
        json!({ "youtubeIframe": true }),
        json!({ "displayName": "Hijack" }),
        json!({ "slug": "new-slug" }),
    ] {
        let (status, response) = patch(
            app(store.clone(), &sessions),
            "room-1",
            body.clone(),
            Some(&guest_cookie),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "guest refused {body}");
        assert_eq!(response["error"], "unauthorized");
        assert_eq!(response["type"], "bakawatch:problem:unauthorized");
    }
    let stored = read_room(&store, "room-1").await;
    assert!(!stored.room_security.join_password_enabled);
    assert_eq!(stored.display_name, None);
}

#[tokio::test]
async fn moderator_may_only_change_the_display_name() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (owner_cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (mod_cookie, mod_uid) = register(&sessions, &store, "Mod").await;

    let mut state = owner_room(&owner_uid);
    add_participant(
        &mut state,
        &mod_uid,
        Participant::new(
            Role::Moderator,
            bakawatch_schema::instant::from_unix_millis(1),
        ),
        1,
    );
    put_room(&store, &state).await;

    let (status, body) = patch(
        app(store.clone(), &sessions),
        "room-1",
        json!({ "displayName": "Mod Lounge" }),
        Some(&mod_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["displayName"], "Mod Lounge");
    assert_eq!(
        read_room(&store, "room-1").await.display_name.as_deref(),
        Some("Mod Lounge")
    );

    for body in [
        json!({ "joinPassword": "nope" }),
        json!({ "defaultRole": "guest" }),
        json!({ "youtubeIframe": false }),
        json!({ "slug": "mod-slug" }),
    ] {
        let (status, body) = patch(
            app(store.clone(), &sessions),
            "room-1",
            body.clone(),
            Some(&mod_cookie),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "moderator refused {body}");
        assert_eq!(body["error"], "unauthorized");
    }
    let _ = owner_cookie;
}
