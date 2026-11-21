//! Guest and moderator limits: guests change nothing, moderators may only
//! change the display name.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use crate::support::kevy_store::KevyStore;

use bakasync_ws::realtime::state::{Participant, Role, add_participant};

use super::helpers::*;

#[tokio::test]
async fn guest_cannot_change_any_field() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (_owner_cookie, owner_uid) = register(&sessions, &accounts, "Owner").await;
    let (guest_cookie, _) = register(&sessions, &accounts, "Guest").await;
    let rooms = KevyStore::default();
    put_room(&rooms, &owner_room(&owner_uid));

    for body in [
        json!({ "joinPassword": "nope" }),
        json!({ "joinPassword": null }),
        json!({ "defaultRole": "moderator" }),
        json!({ "youtubeIframe": true }),
        json!({ "displayName": "Hijack" }),
        json!({ "slug": "new-slug" }),
    ] {
        let (status, response) = patch(
            app(rooms.clone(), accounts.clone(), &sessions),
            "room-1",
            body.clone(),
            Some(&guest_cookie),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "guest refused {body}");
        assert_eq!(response["error"], "unauthorized");
        assert_eq!(response["type"], "bakasync:problem:unauthorized");
    }
    let stored = read_room(&rooms, "room-1");
    assert!(!stored.room_security.join_password_enabled);
    assert_eq!(stored.display_name, None);
}

#[tokio::test]
async fn moderator_may_only_change_the_display_name() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (owner_cookie, owner_uid) = register(&sessions, &accounts, "Owner").await;
    let (mod_cookie, mod_uid) = register(&sessions, &accounts, "Mod").await;
    let rooms = KevyStore::default();
    let mut state = owner_room(&owner_uid);
    add_participant(
        &mut state,
        &mod_uid,
        Participant::new(Role::Moderator, 1),
        1,
    );
    put_room(&rooms, &state);

    let (status, body) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "displayName": "Mod Lounge" }),
        Some(&mod_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["displayName"], "Mod Lounge");
    assert_eq!(
        read_room(&rooms, "room-1").display_name.as_deref(),
        Some("Mod Lounge")
    );

    for body in [
        json!({ "joinPassword": "nope" }),
        json!({ "defaultRole": "guest" }),
        json!({ "youtubeIframe": false }),
        json!({ "slug": "mod-slug" }),
    ] {
        let (status, body) = patch(
            app(rooms.clone(), accounts.clone(), &sessions),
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
