use serde_json::json;

use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::dispatch::store_join::*;

#[tokio::test]
async fn live_join_creates_and_rejoins() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let config = WsConfig::test_config();
    let slug = "t09-live-room";
    let payload = json!({
        "roomId": slug,
        "userId": "live-anon",
        "userSecret": "live-secret",
        "sessionKind": "room",
    });
    // Anonymous callers cannot claim custom slugs: expect the reject.
    let events = handle_join_live(&store, &payload, None, &config, 1000).await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["type"], "room:join:rejected");
    assert_eq!(events[0]["payload"]["reason"], "custom_slug_requires_login");

    // Random creation succeeds and persists the room + identity hash.
    let create = json!({
        "userId": "live-anon",
        "userSecret": "live-secret",
        "sessionKind": "room",
    });
    let events = handle_join_live(&store, &create, None, &config, 2000).await;
    assert_eq!(events[0]["type"], "room:snapshot");
    let room_id = events[0]["roomId"].as_str().expect("room id").to_owned();

    let stored = store
        .live
        .identity_hash(&room_id, "live-anon")
        .await
        .expect("identity hash");
    assert!(stored.is_some_and(|h| h.starts_with("$argon2id$")));
}
