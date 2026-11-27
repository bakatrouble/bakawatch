//! Permission matrix: who may kick whom, self-kicks, missing targets, and
//! callers without any identity.

use axum::http::StatusCode;
use bakawatch_schema::instant::from_unix_millis;
use serde_json::json;

use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::room::action_detail::{ActionLogDetail, StoredActionLogDetail};
use bakawatch_schema::room::{Participant, Role};

use super::common::*;

#[tokio::test]
async fn owner_kicks_a_guest_and_the_row_and_log_entry_go() {
    let f = fixture().await;
    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.guest.1,
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "room-1");
    assert!(body["participants"].get(&f.guest.1).is_none());

    let stored = read_room(&f.store, "room-1").await;
    assert!(!stored.participants.contains_key(&f.guest.1));
    assert!(stored.participants.contains_key(&f.owner.1));
    let entry = stored.action_log.last().expect("kick logged");
    assert_eq!(entry.action, "participant.kick");
    assert_eq!(entry.actor_id.as_deref(), Some(f.owner.1.as_str()));
    let Some(StoredActionLogDetail::Known(ActionLogDetail::ParticipantKick(detail))) =
        &entry.detail
    else {
        panic!("kick logs a typed detail");
    };
    assert_eq!(detail.target_id, f.guest.1);
    assert_eq!(detail.role, Role::Guest);
}

#[tokio::test]
async fn owner_kicks_a_moderator() {
    let f = fixture().await;
    let (status, _) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.moderator.1,
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !read_room(&f.store, "room-1")
            .await
            .participants
            .contains_key(&f.moderator.1)
    );
}

#[tokio::test]
async fn moderator_kicks_a_guest() {
    let f = fixture().await;
    let (status, _) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.guest.1,
        json!({}),
        Some(&f.moderator.0),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let stored = read_room(&f.store, "room-1").await;
    assert!(!stored.participants.contains_key(&f.guest.1));
    let entry = stored.action_log.last().expect("kick logged");
    assert_eq!(entry.actor_id.as_deref(), Some(f.moderator.1.as_str()));
}

#[tokio::test]
async fn moderator_cannot_kick_a_moderator_or_the_owner() {
    let f = fixture().await;
    let second_mod = register(&f.sessions, &f.store, "Mod2").await;
    let mut state = read_room(&f.store, "room-1").await;
    add_participant(
        &mut state,
        &second_mod.1,
        Participant::new(Role::Moderator, from_unix_millis(1)),
        1,
    );
    put_room(&f.store, &state).await;

    for target in [&second_mod.1, &f.owner.1] {
        let (status, body) = kick(
            app(f.store.clone(), &f.sessions),
            "room-1",
            target,
            json!({}),
            Some(&f.moderator.0),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "target {target}");
        assert_eq!(body["error"], "unauthorized");
    }
    let stored = read_room(&f.store, "room-1").await;
    assert!(stored.participants.contains_key(&second_mod.1));
    assert!(stored.participants.contains_key(&f.owner.1));
}

#[tokio::test]
async fn guests_cannot_kick_anyone() {
    let f = fixture().await;
    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.other_guest.1,
        json!({}),
        Some(&f.guest.0),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
    assert!(
        read_room(&f.store, "room-1")
            .await
            .participants
            .contains_key(&f.other_guest.1)
    );
}

#[tokio::test]
async fn owner_cannot_kick_their_own_entry() {
    let f = fixture().await;
    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.owner.1,
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "cannot_kick_self");
    assert!(
        read_room(&f.store, "room-1")
            .await
            .participants
            .contains_key(&f.owner.1)
    );
}

#[tokio::test]
async fn unknown_target_and_unknown_room_are_not_found() {
    let f = fixture().await;
    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        "nobody",
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "target_not_in_room");

    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-missing",
        &f.guest.1,
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "room_not_found");
}

#[tokio::test]
async fn no_identity_is_forbidden() {
    let f = fixture().await;
    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.guest.1,
        json!({}),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
    assert!(
        read_room(&f.store, "room-1")
            .await
            .participants
            .contains_key(&f.guest.1)
    );
}
