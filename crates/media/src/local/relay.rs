//! Provider channel for the local-file relay (L01).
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
//! owned by the WS state in `bakawatch-ws`): `local-media:ready` marks the
//! owner's socket, a socket close unmarks it. Zero sockets leave the viewer
//! capabilities valid; the range route answers 410 until the owner is back.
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

/// Provider socket id. Mirrors the WS `SocketId` in `bakawatch-ws`: both are `u64`,
/// so values cross the crate boundary unchanged.
pub type SocketId = u64;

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

/// One parked read: the media it asks for and where its answer goes.
#[derive(Debug)]
struct PendingRead {
    room_id: String,
    media_id: String,
    tx: oneshot::Sender<ChunkResult>,
}

/// In-flight `local-media:read` requests, keyed by `requestId`.
#[derive(Clone, Debug, Default)]
pub struct PendingChunks {
    inner: Arc<Mutex<HashMap<String, PendingRead>>>,
}

impl PendingChunks {
    /// Park a read of `media_id` in `room_id`: returns its fresh `requestId`
    /// and the completion end.
    #[must_use]
    pub fn begin(&self, room_id: &str, media_id: &str) -> (String, oneshot::Receiver<ChunkResult>) {
        let mut bytes = [0u8; 16];
        rand::rng().fill(&mut bytes[..]);
        let mut id = String::with_capacity(32);
        for byte in bytes {
            use std::fmt::Write as _;
            let _ = write!(id, "{byte:02x}");
        }
        let (tx, rx) = oneshot::channel();
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                id.clone(),
                PendingRead {
                    room_id: room_id.to_owned(),
                    media_id: media_id.to_owned(),
                    tx,
                },
            );
        (id, rx)
    }

    /// The `(room, media)` a parked request reads, or `None` when it is not
    /// parked (timed out, answered, or unknown).
    #[must_use]
    pub fn target(&self, request_id: &str) -> Option<(String, String)> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(request_id)
            .map(|pending| (pending.room_id.clone(), pending.media_id.clone()))
    }

    /// Deliver a provider answer. Returns `false` when the request already
    /// timed out or is unknown (late/duplicate chunks are dropped).
    #[allow(
        clippy::must_use_candidate,
        reason = "late-chunk delivery is best-effort; callers intentionally ignore `false`."
    )]
    pub fn complete(&self, request_id: &str, result: ChunkResult) -> bool {
        let pending = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(request_id);
        pending.is_some_and(|pending| pending.tx.send(result).is_ok())
    }

    /// Drop a request without answering (timeout cleanup).
    pub fn cancel(&self, request_id: &str) {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(request_id);
    }

    /// In-flight request count. Tests use this to prove no request leaks.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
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
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry((room_id.to_owned(), media_id.to_owned()))
            .and_modify(|entry| {
                owner_user_id.clone_into(&mut entry.owner_user_id);
                entry.sockets.insert(socket);
            })
            .or_insert_with(|| ProviderEntry {
                owner_user_id: owner_user_id.to_owned(),
                sockets: HashSet::from([socket]),
            });
    }

    /// Remove `socket` from one media. Returns `true` when presence hit zero.
    #[must_use]
    pub fn mark_unready(&self, room_id: &str, media_id: &str, socket: SocketId) -> bool {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    #[must_use]
    pub fn socket_gone(&self, socket: SocketId) -> Vec<(String, String, String)> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

    /// Whether `socket` is one of the sockets serving `media_id` in `room`.
    #[must_use]
    pub fn serves(&self, room_id: &str, media_id: &str, socket: SocketId) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(room_id.to_owned(), media_id.to_owned()))
            .is_some_and(|entry| entry.sockets.contains(&socket))
    }

    /// Whether any provider socket currently serves `media_id` in `room`.
    #[must_use]
    pub fn is_online(&self, room_id: &str, media_id: &str) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&(room_id.to_owned(), media_id.to_owned()))
    }

    /// Current owner of `media_id` in `room`, if any socket serves it.
    #[must_use]
    pub fn owner_of(&self, room_id: &str, media_id: &str) -> Option<String> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(room_id.to_owned(), media_id.to_owned()))
            .map(|entry| entry.owner_user_id.clone())
    }
}

// S2C `local-media:read`: ask the provider for `[start, end]` (inclusive).
// `targetUserId` addresses the owner's socket; other members ignore it.
// Built directly as JSON (same shape the WS schema serializes; pinned by
// unit tests) so this crate does not depend on the WS transport.
//
/// @channel /api/ws
/// Read a byte range of a provider-held file.
/// Answered with the requested chunk or an error.
/// @tag local-media
/// @receive LocalMediaRead: $LocalMediaReadMessage
/// @openapi message LocalMediaRead
/// name: local-media:read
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

/// Same event with the owner filled in as the target, built through the
/// same direct JSON (no index writes into built JSON).
#[must_use]
pub fn local_media_read_event_for(
    room_id: &str,
    owner_user_id: &str,
    request_id: &str,
    local_media_id: &str,
    start: u64,
    end: u64,
) -> Value {
    serde_json::json!({
        "type": "local-media:read",
        "roomId": room_id,
        "requestId": request_id,
        "targetUserId": owner_user_id,
        "localMediaId": local_media_id,
        "start": start,
        "end": end,
    })
}

/// Decoded C2S `local-media:chunk` fields the WS transport hands over.
/// A media-owned view (plain borrows, no WS schema import): the WS transport
/// adapts its `LocalMediaChunkMessage` into this before parsing. The
/// provider-error form (`error`) completes the parked read without needing
/// the media id or bytes; the data form requires a trimmed media id and
/// base64 `data`.
#[derive(Clone, Copy, Debug)]
pub struct ChunkMessage<'a> {
    /// Which parked request this answers.
    pub request_id: &'a str,
    /// Media the bytes belong to (JSON form only).
    pub local_media_id: Option<&'a str>,
    /// Raw bytes, base64-encoded (JSON form only).
    pub data: Option<&'a str>,
    /// Provider failure message for this request (JSON form only).
    pub error: Option<&'a str>,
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

/// Parse a decoded C2S `local-media:chunk` message. Whitespace-only ids are
/// rejected, but a padded id keeps its raw form for the parked-request
/// lookup.
pub fn parse_chunk_payload(msg: ChunkMessage<'_>) -> Result<ChunkOutcome, ChunkParseError> {
    // Whitespace-only ids are rejected, but a padded id keeps its raw form
    // for the parked-request lookup.
    if msg.request_id.trim().is_empty() {
        return Err(ChunkParseError::BadPayload);
    }
    if let Some(message) = msg.error {
        return Ok(ChunkOutcome::ProviderError {
            request_id: msg.request_id.to_owned(),
            message: message.to_owned(),
        });
    }
    let local_media_id = msg
        .local_media_id
        .filter(|id| !id.trim().is_empty())
        .ok_or(ChunkParseError::BadPayload)?;
    let encoded = msg.data.ok_or(ChunkParseError::BadPayload)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| ChunkParseError::BadPayload)?;
    Ok(ChunkOutcome::Data(IncomingChunk {
        request_id: msg.request_id.to_owned(),
        local_media_id: local_media_id.to_owned(),
        bytes,
    }))
}

/// Binary fast path for C2S `local-media:chunk`: `u32 BE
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
