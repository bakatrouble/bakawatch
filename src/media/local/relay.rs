//! Provider channel for the local-file relay (L01, PLAN §2.6).
//!
//! Missing blocks are read from the provider browser: the range route
//! publishes S2C `local-media:read` on the room fan-out (addressed to the
//! owner via `targetUserId`), and the provider answers C2S `local-media:chunk`
//! (JSON, or the binary fast path below). Each in-flight request parks a
//! [`oneshot`](tokio::sync::oneshot) sender in [`PendingChunks`] keyed by
//! `requestId`; [`parse_chunk_payload`] / [`parse_chunk_frame`] route the
//! answer back. A request with no answer inside the route's timeout 504s.
//!
//! Provider presence for one media id lives in [`ProviderTable`] (in-process,
//! owned by [`WsState`](crate::ws::WsState)): `local-media:ready` marks the
//! owner's socket, disconnects unmark it. Zero sockets invalidates the room's
//! viewer capabilities (the range route then answers 410).
//!
//! Binary fast path (G03): [`encode_chunk_frame`] / [`parse_chunk_frame`]
//! (`u32 BE id-len || requestId UTF-8 || raw bytes`). Error replies stay on
//! the JSON path. Malformed binary frames are dropped, not closed: one bad
//! block must not kill the provider socket (same as unparsable JSON frames).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use rand::RngExt as _;
use serde_json::Value;
use tokio::sync::oneshot;

use crate::ws::SocketId;

/// Result delivered to one parked provider read.
pub type ChunkResult = Result<Vec<u8>, ChunkError>;

/// Why a provider read failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChunkError {
    /// No chunk arrived inside the request timeout.
    Timeout,
    /// The provider answered with an `error` field.
    Provider(String),
}

/// In-flight `local-media:read` requests, keyed by `requestId`.
#[derive(Clone, Debug, Default)]
pub struct PendingChunks {
    inner: Arc<Mutex<HashMap<String, oneshot::Sender<ChunkResult>>>>,
}

impl PendingChunks {
    /// Park a request: returns its fresh `requestId` and the completion end.
    pub fn begin(&self) -> (String, oneshot::Receiver<ChunkResult>) {
        let mut bytes = [0u8; 16];
        rand::rng().fill(&mut bytes[..]);
        let mut id = String::with_capacity(32);
        for byte in bytes {
            use std::fmt::Write as _;
            write!(id, "{byte:02x}").expect("writing to a String never fails");
        }
        let (tx, rx) = oneshot::channel();
        self.inner
            .lock()
            .expect("pending chunks lock")
            .insert(id.clone(), tx);
        (id, rx)
    }

    /// Deliver a provider answer. Returns `false` when the request already
    /// timed out or is unknown (late/duplicate chunks are dropped).
    pub fn complete(&self, request_id: &str, result: ChunkResult) -> bool {
        let sender = self
            .inner
            .lock()
            .expect("pending chunks lock")
            .remove(request_id);
        sender.is_some_and(|tx| tx.send(result).is_ok())
    }

    /// Drop a request without answering (timeout cleanup).
    pub fn cancel(&self, request_id: &str) {
        self.inner
            .lock()
            .expect("pending chunks lock")
            .remove(request_id);
    }

    /// In-flight request count. Tests use this to prove no request leaks.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.inner.lock().expect("pending chunks lock").len()
    }
}

/// One provider entry: which sockets of the owner currently serve a media id.
#[derive(Clone, Debug)]
struct ProviderEntry {
    owner_user_id: String,
    sockets: HashSet<SocketId>,
}

/// In-process provider presence, keyed by `(room_id, media_id)`.
#[derive(Clone, Debug, Default)]
pub struct ProviderTable {
    inner: Arc<Mutex<HashMap<(String, String), ProviderEntry>>>,
}

impl ProviderTable {
    /// Mark `socket` as serving `media_id` for `owner` in `room`.
    pub fn mark_ready(&self, room_id: &str, media_id: &str, owner_user_id: &str, socket: SocketId) {
        self.inner
            .lock()
            .expect("provider table lock")
            .entry((room_id.to_owned(), media_id.to_owned()))
            .and_modify(|entry| {
                entry.owner_user_id = owner_user_id.to_owned();
                entry.sockets.insert(socket);
            })
            .or_insert_with(|| ProviderEntry {
                owner_user_id: owner_user_id.to_owned(),
                sockets: HashSet::from([socket]),
            });
    }

    /// Remove `socket` from one media. Returns `true` when presence hit zero.
    pub fn mark_unready(&self, room_id: &str, media_id: &str, socket: SocketId) -> bool {
        let mut inner = self.inner.lock().expect("provider table lock");
        let key = (room_id.to_owned(), media_id.to_owned());
        let zero = inner.get_mut(&key).is_some_and(|entry| {
            entry.sockets.remove(&socket);
            entry.sockets.is_empty()
        });
        if zero {
            inner.remove(&key);
        }
        zero
    }

    /// Remove `socket` from every media. Returns the `(room, media, owner)`
    /// triples that hit zero presence and need viewer invalidation.
    pub fn socket_gone(&self, socket: SocketId) -> Vec<(String, String, String)> {
        let mut inner = self.inner.lock().expect("provider table lock");
        let mut zeroed = Vec::new();
        inner.retain(|(room, media), entry| {
            entry.sockets.remove(&socket);
            if entry.sockets.is_empty() {
                zeroed.push((room.clone(), media.clone(), entry.owner_user_id.clone()));
                false
            } else {
                true
            }
        });
        zeroed
    }

    /// Whether any provider socket currently serves `media_id` in `room`.
    #[must_use]
    pub fn is_online(&self, room_id: &str, media_id: &str) -> bool {
        self.inner
            .lock()
            .expect("provider table lock")
            .contains_key(&(room_id.to_owned(), media_id.to_owned()))
    }

    /// Current owner of `media_id` in `room`, if any socket serves it.
    #[must_use]
    pub fn owner_of(&self, room_id: &str, media_id: &str) -> Option<String> {
        self.inner
            .lock()
            .expect("provider table lock")
            .get(&(room_id.to_owned(), media_id.to_owned()))
            .map(|entry| entry.owner_user_id.clone())
    }
}

/// S2C `local-media:read`: ask the provider for `[start, end]` (inclusive).
/// `targetUserId` addresses the owner's socket; other members ignore it.
#[must_use]
pub fn local_media_read_event(
    room_id: &str,
    request_id: &str,
    local_media_id: &str,
    start: u64,
    end: u64,
) -> Value {
    serde_json::json!({
        "type": "local-media:read",
        "roomId": room_id,
        "requestId": request_id,
        "targetUserId": "",
        "localMediaId": local_media_id,
        "start": start,
        "end": end,
    })
}

/// Same event with the owner filled in as the target.
#[must_use]
pub fn local_media_read_event_for(
    room_id: &str,
    owner_user_id: &str,
    request_id: &str,
    local_media_id: &str,
    start: u64,
    end: u64,
) -> Value {
    let mut event = local_media_read_event(room_id, request_id, local_media_id, start, end);
    event["targetUserId"] = Value::String(owner_user_id.to_owned());
    event
}

/// A parsed C2S `local-media:chunk` payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncomingChunk {
    /// Which parked request this answers.
    pub request_id: String,
    /// Media the bytes belong to.
    pub local_media_id: String,
    /// Raw bytes (base64-decoded from `data`).
    pub bytes: Vec<u8>,
}

/// A parsed chunk, including the provider-error form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChunkOutcome {
    /// Bytes for a parked request.
    Data(IncomingChunk),
    /// The provider failed this request (`error` field).
    ProviderError {
        /// Which parked request failed.
        request_id: String,
        /// Provider's message.
        message: String,
    },
}

/// Why a chunk payload was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkParseError {
    /// Missing/empty `requestId`, unreadable shape, or bad base64 `data`.
    BadPayload,
}

/// Parse the inline fields of a C2S `local-media:chunk` envelope payload.
pub fn parse_chunk_payload(payload: &Value) -> Result<ChunkOutcome, ChunkParseError> {
    let request_id = payload
        .get("requestId")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or(ChunkParseError::BadPayload)?;
    if let Some(message) = payload.get("error").and_then(Value::as_str) {
        return Ok(ChunkOutcome::ProviderError {
            request_id: request_id.to_owned(),
            message: message.to_owned(),
        });
    }
    let local_media_id = payload
        .get("localMediaId")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or(ChunkParseError::BadPayload)?;
    let encoded = payload
        .get("data")
        .and_then(Value::as_str)
        .ok_or(ChunkParseError::BadPayload)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| ChunkParseError::BadPayload)?;
    Ok(ChunkOutcome::Data(IncomingChunk {
        request_id: request_id.to_owned(),
        local_media_id: local_media_id.to_owned(),
        bytes,
    }))
}

/// Binary fast path for C2S `local-media:chunk` (PLAN §2.6): `u32 BE
/// id-len || requestId (UTF-8) || raw block bytes`. Errors have no binary
/// form; the provider answers those as JSON `{requestId, error}`.
#[must_use]
pub fn encode_chunk_frame(request_id: &str, bytes: &[u8]) -> Vec<u8> {
    let id = request_id.as_bytes();
    let mut frame = Vec::with_capacity(4 + id.len() + bytes.len());
    frame.extend_from_slice(&u32::try_from(id.len()).unwrap_or(u32::MAX).to_be_bytes());
    frame.extend_from_slice(id);
    frame.extend_from_slice(bytes);
    frame
}

/// Parse a binary chunk frame into the same [`IncomingChunk`] the JSON path
/// uses (`local_media_id` stays empty: delivery is keyed by `request_id`
/// only). Rejects short frames, overlong lengths, bad UTF-8, and empty ids.
pub fn parse_chunk_frame(frame: &[u8]) -> Result<IncomingChunk, ChunkParseError> {
    let err = ChunkParseError::BadPayload;
    let len: [u8; 4] = frame.get(..4).ok_or(err)?.try_into().map_err(|_| err)?;
    let id_len = u32::from_be_bytes(len) as usize;
    let end = 4usize.checked_add(id_len).ok_or(err)?;
    let request_id = std::str::from_utf8(frame.get(4..end).ok_or(err)?).map_err(|_| err)?;
    if request_id.trim().is_empty() {
        return Err(err);
    }
    Ok(IncomingChunk {
        request_id: request_id.to_owned(),
        local_media_id: String::new(),
        bytes: frame.get(end..).ok_or(err)?.to_vec(),
    })
}

#[cfg(test)]
mod tests {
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
        let data = base64::engine::general_purpose::STANDARD.encode([9u8, 8, 7]);
        let payload = serde_json::json!({
            "requestId": "q1",
            "localMediaId": "m",
            "data": data,
        });
        assert_eq!(
            parse_chunk_payload(&payload),
            Ok(ChunkOutcome::Data(IncomingChunk {
                request_id: "q1".to_owned(),
                local_media_id: "m".to_owned(),
                bytes: vec![9, 8, 7],
            }))
        );
        let failed = serde_json::json!({"requestId": "q2", "error": "sliced"});
        assert_eq!(
            parse_chunk_payload(&failed),
            Ok(ChunkOutcome::ProviderError {
                request_id: "q2".to_owned(),
                message: "sliced".to_owned(),
            })
        );
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"requestId": "", "localMediaId": "m", "data": "AA=="}),
            serde_json::json!({"requestId": "q", "data": "AA=="}),
            serde_json::json!({"requestId": "q", "localMediaId": "m"}),
            serde_json::json!({"requestId": "q", "localMediaId": "m", "data": "!!!"}),
        ] {
            assert_eq!(parse_chunk_payload(&bad), Err(ChunkParseError::BadPayload));
        }
    }
}
