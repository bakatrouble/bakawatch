//! binary chunk frame tests (fast path).
//!
//! Frame format: `u32 big-endian id length || requestId (UTF-8) || raw block
//! bytes`. Error replies stay on the JSON path. Malformed frames are dropped,
//! never closed (documented in `relay`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::time::Duration;

use bakawatch_media::local::relay::{
    ChunkMessage, ChunkOutcome, IncomingChunk, PendingChunks, encode_chunk_frame,
};
use bakawatch_realtime::hub::fanout::Fanout;
use bakawatch_schema::ws::LocalMediaChunkMessage;
use base64::Engine as _;

/// Decode the flat JSON envelope into the media-owned view, then parse —
/// the same adaptation the WS transport performs.
fn decode_chunk(payload: &serde_json::Value) -> Result<ChunkOutcome, String> {
    let msg: LocalMediaChunkMessage =
        serde_json::from_value(payload.clone()).map_err(|err| err.to_string())?;
    ChunkOutcome::try_from(ChunkMessage {
        request_id: &msg.request_id,
        local_media_id: msg.local_media_id.as_deref(),
        data: msg.data.as_deref(),
        error: msg.error.as_deref(),
    })
    .map_err(|_| "BadPayload".to_owned())
}

#[test]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "i % 251 < 251 and tiny ids fit u8/u32."
)]
fn frame_round_trip() {
    for (id, bytes) in [
        ("q1", vec![9u8, 8, 7]),
        ("req-abc-123", vec![]),
        ("hex-id", (0..1024).map(|i| (i % 251) as u8).collect()),
    ] {
        let frame = encode_chunk_frame(id, &bytes);
        assert_eq!(&frame[..4], &(id.len() as u32).to_be_bytes());
        let chunk = IncomingChunk::try_from(frame.as_slice()).unwrap();
        assert_eq!(chunk.request_id, id);
        assert_eq!(chunk.bytes, bytes);
    }
}

#[test]
fn frame_malformed_rejected() {
    // Shorter than the 4-byte length prefix.
    assert!(IncomingChunk::try_from(&[0_u8, 0, 1][..]).is_err());
    assert!(IncomingChunk::try_from(&[][..] as &[u8]).is_err());
    // Declared id longer than the frame.
    let mut overlong = (99u32).to_be_bytes().to_vec();
    overlong.extend_from_slice(b"abc");
    assert!(IncomingChunk::try_from(overlong.as_slice()).is_err());
    // Truncated id (declares 3, only 2 present, no body).
    let mut truncated = (3u32).to_be_bytes().to_vec();
    truncated.extend_from_slice(b"ab");
    assert!(IncomingChunk::try_from(truncated.as_slice()).is_err());
    // Bad UTF-8 in the id.
    let mut bad_utf8 = (2u32).to_be_bytes().to_vec();
    bad_utf8.extend_from_slice(&[0xff, 0xfe, 1, 2]);
    assert!(IncomingChunk::try_from(bad_utf8.as_slice()).is_err());
    // Empty / whitespace-only ids are rejected like the JSON path.
    assert!(IncomingChunk::try_from(encode_chunk_frame("", &[1]).as_slice()).is_err());
    assert!(IncomingChunk::try_from(encode_chunk_frame("  ", &[1]).as_slice()).is_err());
}

/// Fake provider in the style of `tests/local_range.rs`: answers
/// `local-media:read` fan-out events by round-tripping the block through the
/// binary wire format, proving a binary chunk completes a parked read.
#[tokio::test]
async fn binary_chunk_completes_pending_read() {
    let fanout = Fanout::new(16);
    let pending = PendingChunks::default();
    let data = vec![7u8, 1, 4, 9, 200];

    let mut rx = fanout.subscribe();
    let worker_pending = pending.clone();
    let worker_data = data.clone();
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = ready_tx.send(());
        while let Ok(event) = rx.recv().await {
            let bakawatch_schema::ws::ServerMessage::LocalMediaRead(read) = &event.value else {
                continue;
            };
            let request_id = read.request_id.as_str();
            // Provider serializes the block as a binary frame; the server
            // parses it back into the same chunk input the JSON path uses.
            let frame = encode_chunk_frame(request_id, &worker_data);
            let chunk = IncomingChunk::try_from(frame.as_slice()).expect("provider frame parses");
            worker_pending.complete(&chunk.request_id, Ok(chunk.bytes));
        }
    });
    ready_rx.await.unwrap();

    let (request_id, parked) = pending.begin("r", "m");
    fanout.publish(bakawatch_schema::shared::FanoutEvent::broadcast(
        bakawatch_schema::ws::ServerMessage::local_media_read("r", &request_id, "", "m", 0, 4),
    ));
    let got = tokio::time::timeout(Duration::from_secs(5), parked)
        .await
        .expect("provider answers in time")
        .expect("sender alive")
        .expect("read succeeds");
    assert_eq!(got, data);
    assert_eq!(pending.pending_count(), 0, "no request may leak");
}

#[tokio::test]
async fn json_path_still_completes_pending_reads() {
    let pending = PendingChunks::default();
    let (id, parked) = pending.begin("r", "m");
    let payload = serde_json::json!({
        "type": "local-media:chunk",
        "requestId": id,
        "localMediaId": "m",
        "data": base64::engine::general_purpose::STANDARD.encode([1u8, 2, 3]),
    });
    match decode_chunk(&payload).expect("json chunk parses") {
        ChunkOutcome::Data(chunk) => {
            assert!(pending.complete(&chunk.request_id, Ok(chunk.bytes)));
        }
        ChunkOutcome::ProviderError { .. } => panic!("expected data"),
    }
    let got = tokio::time::timeout(Duration::from_secs(1), parked)
        .await
        .expect("answer arrives")
        .expect("sender alive")
        .expect("read succeeds");
    assert_eq!(got, vec![1, 2, 3]);

    // Provider-error JSON still routes to the parked request as an error.
    let (err_id, err_rx) = pending.begin("r", "m");
    let failed =
        serde_json::json!({"type": "local-media:chunk", "requestId": err_id, "error": "sliced"});
    match decode_chunk(&failed).expect("error chunk parses") {
        ChunkOutcome::ProviderError {
            request_id,
            message,
        } => {
            assert_eq!(request_id, err_id);
            pending.complete(
                &request_id,
                Err(bakawatch_media::local::ChunkError::Provider(message)),
            );
        }
        ChunkOutcome::Data(_) => panic!("expected provider error"),
    }
    let err = tokio::time::timeout(Duration::from_secs(1), err_rx)
        .await
        .expect("answer arrives")
        .expect("sender alive");
    assert!(matches!(
        err,
        Err(bakawatch_media::local::ChunkError::Provider(_))
    ));
}
