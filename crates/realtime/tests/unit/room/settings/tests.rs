//! Slug rename fan-out: sockets still joined to the old slug hear the move.

use std::collections::HashSet;

use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::room::lifecycle::admission::create_room;
use bakawatch_realtime::room::settings::{SettingsAttempt, SettingsPatch, patch_settings};
use bakawatch_schema::room::caller::{Caller, SiteRole};
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_schema::ws::ServerMessage;
use bakawatch_store::test_helpers::live_store;

fn owner() -> Caller {
    Caller::Account {
        user_id: "user-1".to_owned(),
        site_role: SiteRole::User,
    }
}

fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{prefix}-{}-{}", std::process::id(), nanos % 1_000_000_000)
}

#[tokio::test]
async fn rename_tells_sockets_on_the_old_slug_about_the_move() {
    let store = live_store().await;
    let mut config = WsConfig::test_config();
    config.allow_anonymous = true;
    let old = unique("rename-old");
    let new = unique("rename-new");
    let created = create_room(&store, &owner(), Some(&old), &config)
        .await
        .expect("create room");
    assert_eq!(created, old);

    let hub = RoomHub::new(store.clone());
    let mut rx = hub.subscribe();
    let attempt = SettingsAttempt {
        room_id: &old,
        patch: SettingsPatch {
            slug: Some(new.clone()),
            ..SettingsPatch::default()
        },
        session_actor: std::future::ready(Ok(Some(owner()))),
        anonymous: None,
    };
    let moved = patch_settings(&store, Some(&hub), attempt)
        .await
        .expect("rename");
    assert_eq!(moved.room_id, new);

    let mut events: Vec<FanoutEvent> = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event);
    }
    let renamed: Vec<&FanoutEvent> = events
        .iter()
        .filter(|event| event.value.message_type() == "room:renamed")
        .collect();
    assert_eq!(renamed.len(), 1, "one move notice per rename");
    let notice = renamed[0];
    assert_eq!(notice.room_id.as_deref(), Some(old.as_str()));
    let ServerMessage::RoomRenamed(moved) = &notice.value else {
        panic!("expected room:renamed");
    };
    assert_eq!(moved.payload.room_id, old);
    assert_eq!(moved.payload.next_room_id, new);

    // A socket joined to the old slug receives it; one on the new slug alone
    // does not need it, and a socket on some other room never sees it.
    let on_old: HashSet<String> = HashSet::from([old.clone()]);
    assert!(notice.delivers_to(&on_old, None));
    let elsewhere: HashSet<String> = HashSet::from([unique("elsewhere")]);
    assert!(!notice.delivers_to(&elsewhere, None));
}
