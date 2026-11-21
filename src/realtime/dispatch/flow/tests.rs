use clap::Parser as _;
use serde_json::json;

use super::super::super::room_security::set_join_password;
use super::*;
use crate::config::Cli;

fn test_config(allow_anonymous: bool) -> ServeConfig {
    let mut argv = vec!["bakasync", "--valkey-url", "redis://valkey:6379"];
    if !allow_anonymous {
        argv.push("--allow-anonymous=false");
    }
    Cli::try_parse_from(argv).expect("test config args").serve
}

fn anon_payload(room: Option<&str>) -> Value {
    json!({
        "roomId": room,
        "userId": "anon-1",
        "userSecret": "secret-1",
        "sessionKind": "room",
    })
}

fn account() -> Caller {
    Caller::Account {
        user_id: "user-1".to_owned(),
        site_role: crate::realtime::admission::SiteRole::User,
    }
}

fn join_types(events: &[Value]) -> Vec<&str> {
    events
        .iter()
        .map(|e| e["type"].as_str().expect("event type"))
        .collect()
}

#[test]
fn anonymous_join_creates_with_random_slug_then_rejoins() {
    let config = test_config(true);
    let mut store = FakeStore::default();
    // No roomId: random creation (the landing flow).
    let events = handle_join_fake(&mut store, &anon_payload(None), None, &config, 1000);
    assert_eq!(
        join_types(&events),
        vec!["room:snapshot", "session:capabilities", "room:control"]
    );
    let room_id = events[0]["roomId"].as_str().expect("room id").to_owned();
    assert!(slugs::is_valid_slug(&room_id));
    assert_eq!(
        store.rooms.get(&room_id).expect("persisted").owner_id,
        "anon-1"
    );
    assert!(
        !store.rooms.get(&room_id).expect("persisted").permanent,
        "random-slug rooms are temporary"
    );
    assert_eq!(
        store.rooms.get(&room_id).expect("persisted").empty_since_ms,
        None,
        "the creator's join clears the empty age"
    );

    // Rejoin with the same pair succeeds; a wrong secret does not.
    let again = handle_join_fake(
        &mut store,
        &anon_payload(Some(&room_id)),
        None,
        &config,
        2000,
    );
    assert_eq!(
        join_types(&again),
        vec!["room:snapshot", "session:capabilities", "room:control"]
    );
    let wrong = handle_join_fake(
        &mut store,
        &json!({"roomId": room_id, "userId": "anon-1", "userSecret": "nope"}),
        None,
        &config,
        3000,
    );
    assert_eq!(wrong[0]["type"], "room:join:rejected");
    assert_eq!(wrong[0]["payload"]["reason"], "identity_mismatch");
}

#[test]
fn anonymous_custom_slug_needs_login_and_bare_join_rejects() {
    let config = test_config(true);
    let mut store = FakeStore::default();
    let events = handle_join_fake(
        &mut store,
        &anon_payload(Some("my-room")),
        None,
        &config,
        1000,
    );
    assert_eq!(events[0]["type"], "room:join:rejected");
    assert_eq!(events[0]["payload"]["reason"], "custom_slug_requires_login");

    // Account callers may claim the custom slug.
    let created = handle_join_fake(
        &mut store,
        &anon_payload(Some("my-room")),
        Some(account()),
        &config,
        2000,
    );
    assert_eq!(
        join_types(&created),
        vec!["room:snapshot", "session:capabilities", "room:control"]
    );
    assert!(
        store.rooms.get("my-room").expect("persisted").permanent,
        "custom-slug rooms are permanent"
    );

    // No identity pair and no session: identity_mismatch, never anonymous.
    let bare = handle_join_fake(
        &mut store,
        &json!({"roomId": "my-room"}),
        None,
        &config,
        3000,
    );
    assert_eq!(bare[0]["payload"]["reason"], "identity_mismatch");
}

#[test]
fn wrong_password_rejected_and_snapshot_hides_secrets() {
    let config = test_config(true);
    let mut store = FakeStore::default();
    let created = handle_join_fake(
        &mut store,
        &anon_payload(Some("locked")),
        Some(account()),
        &config,
        1000,
    );
    assert_eq!(created[0]["type"], "room:snapshot");
    set_join_password(
        store.rooms.get_mut("locked").expect("room"),
        "s3cret-pw",
        1500,
    )
    .expect("set password");

    let missing = handle_join_fake(
        &mut store,
        &anon_payload(Some("locked")),
        None,
        &config,
        2000,
    );
    assert_eq!(missing[0]["payload"]["reason"], "password_required");
    let wrong = handle_join_fake(
        &mut store,
        &json!({"roomId": "locked", "userId": "anon-9", "userSecret": "s9",
                    "joinPassword": "wrong"}),
        None,
        &config,
        3000,
    );
    assert_eq!(wrong[0]["payload"]["reason"], "invalid_password");

    // controlToken is dropped: it parses fine and is ignored.
    let with_token = handle_join_fake(
        &mut store,
        &json!({"roomId": "locked", "userId": "anon-9", "userSecret": "s9",
                    "joinPassword": "s3cret-pw", "controlToken": "dropped"}),
        None,
        &config,
        4000,
    );
    assert_eq!(
        join_types(&with_token),
        vec!["room:snapshot", "session:capabilities", "room:control"]
    );
    let text = serde_json::to_string(&with_token[0]).expect("serialize snapshot");
    assert!(!text.contains("joinPasswordHash"), "hash leaked");
    assert!(!text.contains("joinPasswordSalt"), "salt leaked");
}
