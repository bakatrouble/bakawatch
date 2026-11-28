use bakawatch_media::local::relay::*;
use bakawatch_schema::ws::ServerMessage;

use base64::Engine as _;

#[test]
fn pending_request_ids_are_unique_and_completable() {
    let pending = PendingChunks::default();
    let (a, mut rx_a) = pending.begin("r", "m");
    let (b, _) = pending.begin("r", "m");
    assert_ne!(a, b);
    assert_eq!(pending.target(&a), Some(("r".to_owned(), "m".to_owned())));
    assert!(pending.target(&b).is_some(), "second request stays parked");
    assert!(pending.complete(&a, Ok(vec![1, 2, 3])));
    assert_eq!(rx_a.try_recv(), Ok(Ok(vec![1, 2, 3])));
    // Unknown ids complete to false; completing twice fails the second.
    assert!(!pending.complete("nope", Ok(vec![])));
    assert_eq!(pending.target(&a), None);
    pending.cancel(&b);
    assert_eq!(pending.target(&b), None, "cancel drops the parked request");
}

#[test]
fn only_the_serving_socket_is_a_provider_for_the_read() {
    let table = ProviderTable::default();
    table.mark_ready("r", "m", "owner", 1);
    assert!(table.serves("r", "m", 1));
    // A guest's socket (or any socket not marked ready for this media) does
    // not serve it, and neither does the same socket for another media.
    assert!(!table.serves("r", "m", 2));
    assert!(!table.serves("r", "other", 1));
    assert!(!table.serves("other-room", "m", 1));
    assert!(table.mark_unready("r", "m", 1));
    assert!(!table.serves("r", "m", 1));
}

#[test]
fn provider_presence_counts_sockets_per_media() {
    let table = ProviderTable::default();
    assert!(!table.is_online("r", "m"));
    table.mark_ready("r", "m", "owner", 1);
    table.mark_ready("r", "m", "owner", 2);
    assert!(table.is_online("r", "m"));
    assert!(!table.mark_unready("r", "m", 1));
    assert!(table.is_online("r", "m"));
    // The last socket going away reports the owner the media was served by.
    assert_eq!(
        table.socket_gone(2),
        vec![("r".to_owned(), "m".to_owned(), "owner".to_owned())]
    );
    assert!(!table.is_online("r", "m"));
    // Unknown media unmarks to false, never panics.
    assert!(!table.mark_unready("r", "m", 9));
}

#[test]
fn socket_gone_reports_only_zeroed_media() {
    let table = ProviderTable::default();
    table.mark_ready("r", "a", "owner", 1);
    table.mark_ready("r", "b", "owner", 1);
    table.mark_ready("r", "b", "owner", 2);
    let zeroed = table.socket_gone(1);
    assert_eq!(
        zeroed,
        vec![("r".to_owned(), "a".to_owned(), "owner".to_owned())]
    );
    assert!(!table.is_online("r", "a"));
    assert!(table.is_online("r", "b"));
}

#[test]
fn read_event_targets_the_owner() {
    let event = ServerMessage::local_media_read("r", "q1", "owner", "m", 0, 100);
    assert_eq!(event.message_type(), "local-media:read");
    let ServerMessage::LocalMediaRead(read) = event else {
        panic!("expected local-media:read");
    };
    assert_eq!(read.room_id, "r");
    assert_eq!(read.request_id, "q1");
    assert_eq!(read.target_user_id, "owner");
    assert_eq!(read.local_media_id, "m");
    assert_eq!(read.start, 0);
    assert_eq!(read.end, 100);
}

#[test]
fn emitted_events_match_the_ws_wire_shapes() {
    // Pinned end-to-end: the typed event must serialize to exactly this.
    assert_eq!(
        ServerMessage::local_media_read("r", "q", "", "m", 0, 4).into_value(),
        serde_json::json!({
            "type": "local-media:read",
            "roomId": "r",
            "requestId": "q",
            "targetUserId": "",
            "localMediaId": "m",
            "start": 0,
            "end": 4,
        })
    );
}

#[test]
fn chunk_parses_data_and_provider_errors() {
    /// Adapt the flat envelope into the media-owned view, then parse —
    /// the same adaptation the WS transport performs.
    fn decode(payload: &serde_json::Value) -> Result<ChunkOutcome, ChunkParseError> {
        ChunkOutcome::try_from(ChunkMessage {
            request_id: payload
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            local_media_id: payload.get("localMediaId").and_then(|v| v.as_str()),
            data: payload.get("data").and_then(|v| v.as_str()),
            error: payload.get("error").and_then(|v| v.as_str()),
        })
    }

    let data = base64::engine::general_purpose::STANDARD.encode([9u8, 8, 7]);
    let payload = serde_json::json!({
        "type": "local-media:chunk",
        "requestId": "q1",
        "localMediaId": "m",
        "data": data,
    });
    assert_eq!(
        decode(&payload),
        Ok(ChunkOutcome::Data(IncomingChunk {
            request_id: "q1".to_owned(),
            local_media_id: "m".to_owned(),
            bytes: vec![9, 8, 7],
        }))
    );
    let failed =
        serde_json::json!({"type": "local-media:chunk", "requestId": "q2", "error": "sliced"});
    assert_eq!(
        decode(&failed),
        Ok(ChunkOutcome::ProviderError {
            request_id: "q2".to_owned(),
            message: "sliced".to_owned(),
        })
    );
    for bad in [
        serde_json::json!({"type": "local-media:chunk"}),
        serde_json::json!({"type": "local-media:chunk", "requestId": "", "localMediaId": "m", "data": "AA=="}),
        serde_json::json!({"type": "local-media:chunk", "requestId": "q", "data": "AA=="}),
        serde_json::json!({"type": "local-media:chunk", "requestId": "q", "localMediaId": "m"}),
        serde_json::json!({"type": "local-media:chunk", "requestId": "q", "localMediaId": "m", "data": "!!!"}),
    ] {
        assert_eq!(decode(&bad), Err(ChunkParseError::BadPayload));
    }
}
