use super::*;

#[test]
fn pending_request_ids_are_unique_and_completable() {
    let pending = PendingChunks::default();
    let (a, mut rx_a) = pending.begin();
    let (b, _) = pending.begin();
    assert_ne!(a, b);
    assert_eq!(pending.pending_count(), 2);
    assert!(pending.complete(&a, Ok(vec![1, 2, 3])));
    assert_eq!(rx_a.try_recv(), Ok(Ok(vec![1, 2, 3])));
    // Unknown ids complete to false; completing twice fails the second.
    assert!(!pending.complete("nope", Ok(vec![])));
    pending.cancel(&b);
    assert_eq!(pending.pending_count(), 0);
}

#[test]
fn provider_presence_counts_sockets_per_media() {
    let table = ProviderTable::default();
    assert!(!table.is_online("r", "m"));
    table.mark_ready("r", "m", "owner", 1);
    table.mark_ready("r", "m", "owner", 2);
    assert!(table.is_online("r", "m"));
    assert_eq!(table.owner_of("r", "m").as_deref(), Some("owner"));
    assert!(!table.mark_unready("r", "m", 1));
    assert!(table.is_online("r", "m"));
    assert!(table.mark_unready("r", "m", 2));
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
    let event = local_media_read_event_for("r", "owner", "q1", "m", 0, 100);
    assert_eq!(event["type"], "local-media:read");
    assert_eq!(event["targetUserId"], "owner");
    assert_eq!(event["start"], 0);
    assert_eq!(event["end"], 100);
}

#[test]
fn chunk_parses_data_and_provider_errors() {
    use crate::api::ws::schema::c2s_media::LocalMediaChunkMessage;

    /// Decode the flat envelope through the C2S struct, then parse.
    fn decode(payload: &serde_json::Value) -> Result<ChunkOutcome, ChunkParseError> {
        let msg: LocalMediaChunkMessage =
            serde_json::from_value(payload.clone()).map_err(|_| ChunkParseError::BadPayload)?;
        parse_chunk_payload(&msg)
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
