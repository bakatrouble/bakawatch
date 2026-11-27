//! `playlist:item:error` marks the reported item failed for the whole room,
//! the same status the resolver's own failure sets, so the row offers retry
//! and skip. The error text rides in the `ingestError` extra that the
//! snapshot and the row read.

use serde_json::json;

use bakawatch_realtime::playlist::cmd::PlaylistCtx;
use bakawatch_realtime::resolve::live::apply_sync_op;
use bakawatch_schema::room::action_detail::{
    ActionLogDetail, PlaylistItemErrorDetail, StoredActionLogDetail,
};
use bakawatch_schema::room::{OwnerKind, PlaylistItem, RoomState, create_room_state};
use bakawatch_schema::shared::playlist::command::decode_playlist_command;
use bakawatch_schema::ws::ClientMessage;

const NOW: i64 = 1_700_000_000_000;

fn ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: Some("owner-1"),
        now_ms: NOW,
        playlist_limit: 50,
        action_log_limit: 500,
    }
}

fn ready_item(id: &str) -> PlaylistItem {
    PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: id.to_owned(),
        name: id.to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/v.mp4".to_owned(),
        playable_url: "https://cdn.example/v.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        ..Default::default()
    }
}

fn room_with(item_id: &str) -> RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(ready_item(item_id));
    state
}

/// Decode the flat envelope through the wire struct, then run the op the
/// transport runs, with the mutation permission the sender holds.
fn send(state: &mut RoomState, msg_type: &str, fields: serde_json::Value) {
    let mut envelope = fields;
    envelope
        .as_object_mut()
        .expect("fields object")
        .insert("type".to_owned(), json!(msg_type));
    let cmd = decode_playlist_command(msg_type, &envelope).expect("valid envelope");
    apply_sync_op(state, &cmd, &ctx(), true).expect("op applies");
}

/// A player-reported error marks the item `error` with the message, so the
/// room shows it failed and offers retry.
#[test]
fn item_error_marks_the_item_failed_for_the_room() {
    let mut state = room_with("item-1");

    send(
        &mut state,
        "playlist:item:error",
        json!({"itemId": "item-1", "error": "player: source not supported"}),
    );

    let item = &state.playlist[0];
    assert_eq!(item.ingest_status, "error");
    assert_eq!(
        item.ingest_error.as_deref(),
        Some("player: source not supported")
    );
}

/// The error is recorded in the action log with the item id and message.
#[test]
fn item_error_is_logged_with_item_and_message() {
    let mut state = room_with("item-1");

    send(
        &mut state,
        "playlist:item:error",
        json!({"itemId": "item-1", "error": "boom"}),
    );

    let entry = state.action_log.last().expect("action log has an entry");
    assert_eq!(entry.action, "playlist.item_error");
    assert_eq!(
        entry.detail,
        Some(StoredActionLogDetail::Known(
            ActionLogDetail::PlaylistItemError(PlaylistItemErrorDetail {
                item_id: "item-1".to_owned(),
                error: "boom".to_owned(),
            })
        ))
    );
}

/// The frame the web client sends (requestId stamped by the socket) decodes
/// as a client message, so the transport routes it to the handler.
#[test]
fn web_item_error_frame_decodes_as_a_client_message() {
    let frame = json!({
        "type": "playlist:item:error",
        "requestId": "req-1",
        "roomId": "room-1",
        "itemId": "item-1",
        "error": "boom",
    });
    let msg: ClientMessage = serde_json::from_value(frame).expect("client message decodes");
    assert!(matches!(msg, ClientMessage::PlaylistItemError(_)));
}
