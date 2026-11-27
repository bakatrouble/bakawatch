//! Join + playback sync: two WS clients in one room; the owner's
//! `playback:pause` fans `room:control` out to the room, while the same
//! command from a guest is answered with `room:error` / `unauthorized` only.
//!
//! Needs live Valkey: `VALKEY_TEST_URL=redis://127.0.0.1:<port>
//! cargo test --test e2e -- --ignored`
//! (start Valkey with
//! `docker run -d --rm -p 127.0.0.1:<port>:6379 valkey/valkey:9.1-alpine`).

use std::time::Duration;

use futures_util::SinkExt as _;
use tokio_tungstenite::tungstenite::Message;

use super::harness as h;

const TIMEOUT: Duration = Duration::from_secs(10);

fn play_frame(room: &str) -> Message {
    Message::Text(
        serde_json::json!({
            "type": "playback:play",
            "roomId": room,
            "currentTimeMs": 1000,
        })
        .to_string()
        .into(),
    )
}

fn pause_frame(room: &str) -> Message {
    Message::Text(
        serde_json::json!({
            "type": "playback:pause",
            "roomId": room,
            "currentTimeMs": 1000,
        })
        .to_string()
        .into(),
    )
}

#[tokio::test]
async fn owner_pause_fans_out_guest_pause_rejected() {
    let e2e = h::spawn(true).await;
    let tag = h::unique_tag();
    let slug = format!("sync-{tag}");

    // Owner (logged in) creates the room; a guest joins it.
    let username = format!("e2esync{tag}");
    let (uid, cookie) = h::register(&e2e, &username).await;
    h::create_room(&e2e, &cookie, Some(&slug)).await;
    let mut owner = h::ws_connect(&e2e, Some(&cookie)).await;
    owner.send(h::authed_join(Some(&slug))).await.unwrap();
    let snapshot = h::next_of_type(&mut owner, "room:snapshot", TIMEOUT)
        .await
        .expect("owner snapshot");
    assert_eq!(snapshot["payload"]["owners"][0], uid.as_str());

    let mut guest = h::ws_connect(&e2e, None).await;
    guest
        .send(h::anon_join(Some(&slug), "guest-1", "guest-secret"))
        .await
        .unwrap();
    let joined = h::next_of_type(&mut guest, "room:snapshot", TIMEOUT)
        .await
        .expect("guest snapshot");
    assert_eq!(joined["roomId"], slug.as_str());

    // Baseline generation so the control-triggered frames are recognizable.
    let before = h::drain_control_generation(&mut guest, Duration::from_millis(600)).await;

    // A new room starts paused, and a pause on a paused room changes nothing:
    // the owner starts playback first so the pause is a real transition.
    owner.send(play_frame(&slug)).await.unwrap();
    let playing = loop {
        let event = h::next_of_type(&mut guest, "room:control", TIMEOUT)
            .await
            .expect("guest must see the play control");
        let generation = event["payload"]["generation"].as_i64().unwrap_or(0);
        if generation > before {
            break event;
        }
    };
    assert_eq!(playing["payload"]["position"]["playback"]["paused"], false);
    let before = playing["payload"]["generation"].as_i64().unwrap_or(0);

    // Owner pauses: the guest sees a newer `room:control`.
    owner.send(pause_frame(&slug)).await.unwrap();
    let control = loop {
        let event = h::next_of_type(&mut guest, "room:control", TIMEOUT)
            .await
            .expect("guest must see the pause control");
        let generation = event["payload"]["generation"].as_i64().unwrap_or(0);
        if generation > before {
            break event;
        }
    };
    assert_eq!(control["roomId"], slug.as_str());
    assert_eq!(control["payload"]["position"]["playback"]["paused"], true);

    // Guest pauses: answered with `room:error` / `unauthorized`, no fan-out.
    guest.send(pause_frame(&slug)).await.unwrap();
    let error = h::next_of_type(&mut guest, "room:error", TIMEOUT)
        .await
        .expect("guest pause must be rejected");
    assert_eq!(error["payload"]["code"], "unauthorized");

    h::cleanup_room(&e2e.store, &slug).await;
    h::cleanup_user(&e2e.store, &uid, &username);
}
