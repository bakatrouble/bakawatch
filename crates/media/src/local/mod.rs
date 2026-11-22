//! Local-file relay (L01): HTTP range route + provider channel.
//!
//! The provider browser holds the `File`; the server never sees uploads
//! (`POST /api/media/local` stays 410). Viewers fetch byte ranges through
//! `GET/HEAD /api/media/local/{id}?vt=&uid=` (the API range route),
//! which validates a viewer capability ([`viewer`]), parses the `Range`
//! header ([`range`]), serves 256 KiB blocks from the block cache
//! ([`blocks`]), and reads missing blocks from the provider over the WS
//! fan-out ([`relay`]).
//!
//! Wire shapes: S2C `local-media:read
//! {requestId,localMediaId,start,end}`, C2S `local-media:chunk
//! {requestId,localMediaId,data?,error?}` (JSON with base64 `data`, or the
//! binary-frame fast path `u32 BE id-len || requestId || raw bytes` via
//! [`relay::encode_chunk_frame`] / [`relay::parse_chunk_frame`]), C2S
//! `local-media:ready {localMediaId,name?,size?,contentType?,ready?}`.
//!
//! `playlist:add:local` inserts the item op in the WS realtime layer,
//! so relay meta is published by `local-media:ready` and the matching item
//! flips to `ready` there.

pub mod blocks;
pub mod hls;
pub mod range;
pub mod relay;
pub mod serve;
pub mod viewer;

pub use blocks::{BLOCK_BYTES, blocks_for_range};
pub use hls::{
    ABR_PUBLISH_MESSAGE_TYPE, ABR_READY_MESSAGE_TYPE, AbrPublish, AbrPublishError,
    AbrPublishFields, HLS_CONTENT_TYPE, HLS_MAX_AGE_SECS, MAX_VARIANTS, MIN_VARIANTS, SEGMENT_SECS,
    abr_ready_event, apply_abr_to_meta, master_playlist_text, parse_abr_publish, plan_segments,
    variant_playlist_text,
};
pub use range::{
    MAX_AGE_SECS, MAX_SINGLE_READ_BYTES, ParsedRange, RangeError, content_range_value,
    parse_range_header,
};
pub use relay::{
    ChunkError, ChunkMessage, ChunkOutcome, ChunkParseError, IncomingChunk, PendingChunks,
    ProviderTable, SocketId, encode_chunk_frame, local_media_read_event,
    local_media_read_event_for, parse_chunk_frame, parse_chunk_payload,
};
pub use viewer::{
    ValidateOutcome, hash_viewer_token, invalidate_room_viewers, invalidate_viewer,
    issue_viewer_capability, mint_viewer_token, validate_viewer_capability,
};
