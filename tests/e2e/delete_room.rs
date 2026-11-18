//! Room deletion: the owner deletes with the right confirm (`204`),
//! connected sockets get `room:deleted` and close, a later join is rejected
//! (creating nothing), and the slug is free for a new claim.
//!
//! Needs live Valkey: `VALKEY_TEST_URL=redis://127.0.0.1:<port>
//! cargo test --test e2e -- --ignored`
//! (start Valkey with
//! `docker run -d --rm -p 127.0.0.1:<port>:6379 valkey/valkey:9.1-alpine`).

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use tokio_tungstenite::tungstenite::Message;

use super::harness as h;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Read until the socket closes; returns (saw `room:deleted`, close code).
async fn read_until_close(ws: &mut h::WsStream) -> (bool, Option<u16>) {
    let mut saw_deleted = false;
    let outcome = tokio::time::timeout(TIMEOUT, async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(text))) => {
                    let value: serde_json::Value = serde_json::from_str(&text).expect("S2C JSON");
                    if value["type"] == "room:deleted" {
                        saw_deleted = true;
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    return frame.map(|f| u16::from(f.code));
                }
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return None,
            }
        }
    })
    .await
    .expect("socket must close after room:deleted");
    (saw_deleted, outcome)
}

#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored (valkey/valkey:9.1-alpine)"]
#[tokio::test]
async fn owner_delete_kicks_sockets_and_frees_slug() {
    let e2e = h::spawn(true).await;
    let tag = h::unique_tag();
    let slug = format!("gone-{tag}");
    let username = format!("e2edel{tag}");
    let (uid, cookie) = h::register(&e2e, &username).await;

    let mut owner = h::ws_connect(&e2e, Some(&cookie)).await;
    owner.send(h::authed_join(Some(&slug))).await.unwrap();
    h::next_of_type(&mut owner, "room:snapshot", TIMEOUT)
        .await
        .expect("owner snapshot");

    let mut guest = h::ws_connect(&e2e, None).await;
    guest
        .send(h::anon_join(Some(&slug), "guest-del", "guest-secret"))
        .await
        .unwrap();
    h::next_of_type(&mut guest, "room:snapshot", TIMEOUT)
        .await
        .expect("guest snapshot");

    // Owner deletes with the right confirm: 204.
    let body = serde_json::json!({ "confirm": slug }).to_string();
    let response = e2e
        .client
        .delete(format!("{}/api/rooms/{slug}", e2e.http_base))
        .header("content-type", "application/json")
        .header("cookie", cookie.clone())
        .body(body)
        .send()
        .await
        .expect("delete request");
    assert_eq!(response.status(), 204);

    // Both sockets get `room:deleted`, then the server closes them.
    let (owner_saw, owner_code) = read_until_close(&mut owner).await;
    let (guest_saw, guest_code) = read_until_close(&mut guest).await;
    assert!(owner_saw, "owner must see room:deleted");
    assert!(guest_saw, "guest must see room:deleted");
    assert_eq!(owner_code, Some(1000));
    assert_eq!(guest_code, Some(1000));

    // Deleting again is 404: the room is gone.
    let response = e2e
        .client
        .delete(format!("{}/api/rooms/{slug}", e2e.http_base))
        .header("content-type", "application/json")
        .header("cookie", cookie.clone())
        .body(serde_json::json!({ "confirm": slug }).to_string())
        .send()
        .await
        .expect("second delete");
    assert_eq!(response.status(), 404);

    // An anonymous join of the deleted custom slug is rejected: nothing is
    // created behind the scenes.
    let mut late = h::ws_connect(&e2e, None).await;
    late.send(h::anon_join(Some(&slug), "late-1", "late-secret"))
        .await
        .unwrap();
    let rejected = h::next_of_type(&mut late, "room:join:rejected", TIMEOUT)
        .await
        .expect("join of a deleted room must be rejected");
    assert_eq!(rejected["payload"]["reason"], "custom_slug_requires_login");

    // The slug is free: the owner claims it again over a fresh socket.
    let mut reclaim = h::ws_connect(&e2e, Some(&cookie)).await;
    reclaim.send(h::authed_join(Some(&slug))).await.unwrap();
    let snapshot = h::next_of_type(&mut reclaim, "room:snapshot", TIMEOUT)
        .await
        .expect("re-claim snapshot");
    assert_eq!(snapshot["roomId"], slug.as_str());
    assert_eq!(snapshot["payload"]["ownerId"], uid.as_str());

    h::cleanup_room(&e2e.store, &slug).await;
    h::cleanup_user(&e2e.store, &uid, &username).await;
}
