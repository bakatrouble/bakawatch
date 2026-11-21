use super::super::state::{OwnerKind, create_room_state};
use super::*;

#[test]
fn room_state_key_has_no_ttl_semantics() {
    // put_room_state must use the persistent room key (SET, no TTL).
    assert_eq!(keys::room_state("abc"), "room:abc:state");
    let state = create_room_state("abc", "u1", OwnerKind::User, 1);
    let json = serde_json::to_string(&state).expect("serialize");
    let back: RoomState = serde_json::from_str(&json).expect("parse");
    assert_eq!(back, state);
}

#[test]
fn decode_state_message_round_trip() {
    let state = create_room_state("abc", "u1", OwnerKind::User, 1);
    let payload = state_publish_payload(&state);
    let (revision, back) = decode_state_message(&payload).expect("decodes");
    assert_eq!(revision, state.revision);
    assert_eq!(back.expect("inline state"), state);
}

#[test]
fn decode_state_message_null_state_is_revision_only() {
    assert_eq!(
        decode_state_message(r#"{"revision":7,"state":null}"#),
        Some((7, None))
    );
    assert_eq!(decode_state_message(r#"{"revision":7}"#), Some((7, None)));
}

#[test]
fn decode_state_message_malformed_falls_back() {
    // Present-but-corrupt state degrades to a revision-only envelope so
    // the caller does one GET instead of dropping the update. "Corrupt"
    // means valid JSON that is not a RoomState (an object missing its
    // required fields, or a wrong JSON type).
    assert_eq!(
        decode_state_message(r#"{"revision":9,"state":{"bogus":true}}"#),
        Some((9, None))
    );
    // A state of the wrong JSON type is corrupt too, not a hard error.
    assert_eq!(
        decode_state_message(r#"{"revision":9,"state":"oops"}"#),
        Some((9, None))
    );
    assert_eq!(
        decode_state_message(r#"{"revision":9,"state":42}"#),
        Some((9, None))
    );
    // A missing or non-u64 revision carries no envelope at all.
    assert_eq!(decode_state_message(r#"{"state":null}"#), None);
    assert_eq!(
        decode_state_message(r#"{"revision":"9","state":null}"#),
        None
    );
    assert_eq!(
        decode_state_message(r#"{"revision":null,"state":null}"#),
        None
    );
    assert_eq!(
        decode_state_message(r#"{"revision":-1,"state":null}"#),
        None
    );
    assert_eq!(decode_state_message("not json"), None);
    assert_eq!(decode_state_message("null"), None);
    assert_eq!(decode_state_message("[1,2]"), None);
    // Serde structs also accept sequences; a bare array is not an
    // envelope even when its positions look field-shaped.
    assert_eq!(decode_state_message("[7,null]"), None);
    // An envelope that is not valid JSON at all carries nothing.
    assert_eq!(
        decode_state_message(r#"{"revision":9,"state":{not json}}"#),
        None
    );
}

/// Live-Valkey round-trip for the room record. Ignored by default;
/// run with a real Valkey, e.g.:
/// `VALKEY_TEST_URL=redis://127.0.0.1:6399 cargo test -- --ignored`
#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
#[tokio::test]
async fn live_valkey_room_state_roundtrip() {
    let url = std::env::var("VALKEY_TEST_URL")
        .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
    let store = Store::connect(&url).await.expect("connect to Valkey");

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let room_id = format!("t05-test-{stamp}");
    let mut state = create_room_state(&room_id, "u1", OwnerKind::User, 1_700_000_000_000);
    state.generation = 7;

    assert_eq!(store.get_room_state(&room_id).await.expect("get"), None);
    store.put_room_state(&state).await.expect("put");
    assert_eq!(
        store.get_room_state(&room_id).await.expect("get back"),
        Some(state)
    );
    assert_eq!(
        store
            .ttl(&keys::room_state(&room_id))
            .await
            .expect("ttl of room state"),
        None,
        "rooms have no TTL"
    );
    store
        .del(&keys::room_state(&room_id))
        .await
        .expect("cleanup");
}

/// Live-Valkey CAS fencing for the room record. Ignored by default; run
/// with a real Valkey, e.g.:
/// `VALKEY_TEST_URL=redis://127.0.0.1:6399 cargo test -- --ignored`
#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
#[tokio::test]
async fn live_valkey_room_state_cas() {
    let url = std::env::var("VALKEY_TEST_URL")
        .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
    let store = Store::connect(&url).await.expect("connect to Valkey");

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let room_id = format!("t05-cas-{stamp}");
    let mut state = create_room_state(&room_id, "u1", OwnerKind::User, 1_700_000_000_000);
    assert!(matches!(
        store
            .cas_room_state(&room_id, 0, state.clone())
            .await
            .expect("cas"),
        CasOutcome::Missing
    ));
    store.put_room_state(&state).await.expect("put");
    // Stale expectation loses and reports the current record.
    let mut stale = state.clone();
    stale.playback.paused = false;
    stale.revision = 1;
    let conflict = store.cas_room_state(&room_id, 9, stale).await.expect("cas");
    assert!(matches!(conflict, CasOutcome::Conflict(Some(_))));
    // Fresh expectation wins.
    state.playback.paused = false;
    state.revision = 1;
    assert!(matches!(
        store.cas_room_state(&room_id, 0, state).await.expect("cas"),
        CasOutcome::Applied(_)
    ));
    let back = store
        .get_room_state(&room_id)
        .await
        .expect("get back")
        .expect("present");
    assert!(!back.playback.paused);
    assert_eq!(back.revision, 1);
    store
        .del(&keys::room_state(&room_id))
        .await
        .expect("cleanup");
}
