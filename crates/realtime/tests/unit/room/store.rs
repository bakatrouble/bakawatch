use bakawatch_realtime::room::store::*;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;
use bakawatch_store::publish::state_publish_payload;
use bakawatch_store::room_state::CasOutcome;
use bakawatch_store::valkey::keys;

#[test]
fn room_state_key_holds_the_ephemeral_half() {
    // The live key is the ephemeral half of the record: it is written with a
    // plain SET (no TTL), so a restartless room keeps its playback anchor.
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

#[tokio::test]
async fn no_op_mutation_skips_the_cas() {
    // A mutation that leaves the record as loaded must not store anything:
    // no CAS call, so the revision and any publish stay where they were.
    let state = create_room_state("abc", "u1", OwnerKind::User, 1);
    let cas_calls = std::cell::Cell::new(0_u32);
    let loaded = state.clone();
    let (saved, out) = room_state_update_with(
        || {
            let loaded = loaded.clone();
            async move { Ok(Some(loaded)) }
        },
        |_, _next: RoomState| {
            cas_calls.set(cas_calls.get() + 1);
            async { Ok(CasOutcome::Missing) }
        },
        |_: &mut RoomState| Ok::<bool, ()>(false),
    )
    .await
    .expect("no-op update succeeds");
    assert_eq!(cas_calls.get(), 0);
    assert!(!out);
    assert_eq!(saved, state);
}

#[tokio::test]
async fn real_mutation_still_stores_with_a_revision_bump() {
    let state = create_room_state("abc", "u1", OwnerKind::User, 1);
    let loaded = state.clone();
    let expected_revision = state.revision;
    let (saved, ()) = room_state_update_with(
        || {
            let loaded = loaded.clone();
            async move { Ok(Some(loaded)) }
        },
        move |expected, next: RoomState| {
            assert_eq!(expected, expected_revision);
            async move { Ok(CasOutcome::Applied(next)) }
        },
        |s: &mut RoomState| {
            s.generation += 1;
            Ok::<(), ()>(())
        },
    )
    .await
    .expect("changed update succeeds");
    assert_eq!(saved.revision, expected_revision + 1);
    assert_eq!(saved.generation, state.generation + 1);
}

/// Sixteen writers on one room through `room_state_update`. Each waits for the
/// room's commit lock instead of racing it, so none spends the conflict budget
/// (`ROOM_STATE_CAS_MAX_ATTEMPTS`) and every write lands once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sixteen_concurrent_updates_on_one_room_all_apply() {
    let store = bakawatch_store::test_helpers::live_store().await;
    store
        .live
        .put_state(&create_room_state(
            "busy-room",
            "owner-1",
            OwnerKind::User,
            1_700_000_000_000,
        ))
        .await
        .expect("seed");
    let mut writers = Vec::new();
    for n in 0..16 {
        let store = store.clone();
        writers.push(tokio::spawn(async move {
            room_state_update(&store, "busy-room", |room: &mut RoomState| {
                room.playlist.push(bakawatch_schema::room::PlaylistItem {
                    id: format!("w{n}"),
                    source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
                    ..Default::default()
                });
                room.structural_revision = room.structural_revision.saturating_add(1);
                Ok::<(), std::convert::Infallible>(())
            })
            .await
        }));
    }
    for writer in writers {
        writer
            .await
            .expect("join")
            .expect("a queued writer exhausted the conflict budget");
    }
    let room = store
        .live
        .get_state("busy-room")
        .await
        .expect("read")
        .expect("room");
    assert_eq!(room.playlist.len(), 16, "a write was lost");
}
