//! Flat WebSocket message schemas for the AsyncAPI document.
//!
//! The wire envelope is flat: `{type, requestId?, sourceUserId?, …fields
//! inline}`. Every struct here models one message exactly that way — the
//! discriminator `type`, the optional envelope meta (`requestId`,
//! `sourceUserId`), and the message fields side by side. S2C events that
//! carry a nested `payload` object model it as an ordinary typed message
//! field.
//!
//! These types run at runtime: emitters serialise them and handlers decode
//! them (`build.rs` reads the doc comments (`@openapi`, `@channel`) and
//! writes `docs/asyncapi/asyncapi.yaml`).
//! Doc comments become schema descriptions, and each message's `type` is
//! pinned to its wire name with a `const`.

pub mod client;
pub mod envelope;
pub mod server;

pub use client::media::{
    AbrPublishMessage, LocalMediaChunkMessage, LocalMediaReadyMessage, ViewerRemintMessage,
};
pub use client::message::ClientMessage;
pub use client::message_kind::MessageKind;
pub use client::playlist_ingest::PlaylistPreviewMessage;
pub use client::signal::{LocalMediaSignalMessage, SignalBody, SignalType};
pub use envelope::Envelope;
pub use server::media::{
    LocalMediaReadMessage, LocalMediaReadyReplyMessage, LocalMediaSignalReceiveMessage,
};
pub use server::message::ServerMessage;

// The `/api/ws` channel for the AsyncAPI document. oas-forge reads the doc
// blocks below (`build.rs` regenerates the document on every build); nothing
// here runs.

/// @asyncapi
/// asyncapi: 3.1.0
/// info: { title: bakasync WebSocket API, version: "{{CARGO_PKG_VERSION}}", description: "The room WebSocket: one socket per room page, all messages in both directions." }
/// servers:
///   homelab: { host: 127.0.0.1:3000, protocol: ws, description: "Single-node homelab deploy. Use wss behind TLS." }
#[allow(dead_code)]
fn asyncapi_root() {}

/// @channel /api/ws
/// Broadcast your presence state to the room.
/// Heartbeat carry: time, paused, loading — staleness dims the viewer entry.
/// @tag presence
/// @send ParticipantUpdate: $ParticipantUpdateMessage
/// @openapi message ParticipantUpdate
/// name: participant:update
#[allow(dead_code)]
fn send_participant_update() {}

/// @channel /api/ws
/// Broadcast a seek-bar probe while scrubbing.
/// Live position preview; cleared on release, never moves playback.
/// @tag presence
/// @send SeekPreview: $SeekPreviewMessage
/// @openapi message SeekPreview
/// name: seek:preview
#[allow(dead_code)]
fn send_seek_preview() {}

/// @channel /api/ws
/// Advertise viewer media preferences.
/// Quality and source choices the provider adapts to.
/// @tag presence
/// @send ViewerMediaPreferences: $ViewerMediaPreferencesMessage
/// @openapi message ViewerMediaPreferences
/// name: viewer:media:preferences
#[allow(dead_code)]
fn send_viewer_media_preferences() {}

/// @channel /api/ws
/// Upload a local file chunk.
/// Binary chunk for a provider-held file, addressed by local media id.
/// @tag local-media
/// @send LocalMediaChunk: $LocalMediaChunkMessage
/// @openapi message LocalMediaChunk
/// name: local-media:chunk
#[allow(dead_code)]
fn send_local_media_chunk() {}

/// @channel /api/ws
/// Announce a local file is ready.
/// Carries name, size, and content type so others can queue it.
/// @tag local-media
/// @send LocalMediaReady: $LocalMediaReadyMessage
/// @openapi message LocalMediaReady
/// name: local-media:ready
#[allow(dead_code)]
fn send_local_media_ready() {}

/// @channel /api/ws
/// Publish local ABR renditions.
/// One entry per variant with size and optional display name.
/// @tag local-media
/// @send AbrPublish: $AbrPublishMessage
/// @openapi message AbrPublish
/// name: local-media:abr:publish
#[allow(dead_code)]
fn send_local_media_abr_publish() {}

/// @channel /api/ws
/// Ask the provider to re-mint a viewer token.
/// Refreshes an expired capability without rejoining.
/// @tag local-media
/// @send ViewerRemint: $ViewerRemintMessage
/// @openapi message ViewerRemint
/// name: viewer:remint
#[allow(dead_code)]
fn send_viewer_remint() {}

/// @channel /api/ws
/// Exchange a WebRTC signal with a peer.
/// Offer, answer, or ICE candidate routed by target user.
/// @tag local-media
/// @send LocalMediaSignal: $LocalMediaSignalMessage
/// @openapi message LocalMediaSignal
/// name: local-media:webrtc:signal
#[allow(dead_code)]
fn send_local_media_webrtc_signal() {}

/// @channel /api/ws
/// Resume playback.
/// Reanchors from the projected playhead; bumps generation.
/// @tag playback
/// @send PlaybackPlay: $PlaybackPlayMessage
/// @openapi message PlaybackPlay
/// name: playback:play
#[allow(dead_code)]
fn send_playback_play() {}

/// @channel /api/ws
/// Pause playback.
/// Reanchors from the projected playhead; bumps generation.
/// @tag playback
/// @send PlaybackPause: $PlaybackPauseMessage
/// @openapi message PlaybackPause
/// name: playback:pause
#[allow(dead_code)]
fn send_playback_pause() {}

/// @channel /api/ws
/// Seek to a timestamp.
/// Clamped to the item duration; serverNowMs never moves backwards.
/// @tag playback
/// @send PlaybackSeek: $PlaybackSeekMessage
/// @openapi message PlaybackSeek
/// name: playback:seek
#[allow(dead_code)]
fn send_playback_seek() {}

/// @channel /api/ws
/// Set the playback rate.
/// Applies to the anchor; the projected playhead follows.
/// @tag playback
/// @send PlaybackRate: $PlaybackRateMessage
/// @openapi message PlaybackRate
/// name: playback:rate
#[allow(dead_code)]
fn send_playback_rate() {}

/// @channel /api/ws
/// Set the video loop mode.
/// One of off, once, always.
/// @tag playback
/// @send PlaybackLoopVideo: $PlaybackLoopVideoMessage
/// @openapi message PlaybackLoopVideo
/// name: playback:loop:video
#[allow(dead_code)]
fn send_playback_loop_video() {}

/// @channel /api/ws
/// Set the playlist loop mode.
/// One of off, once, always.
/// @tag playback
#[allow(dead_code)]
fn send_playback_loop_playlist() {}

/// @channel /api/ws
/// Jump the playlist to an item.
/// Reanchors playback at the item start.
/// @tag playlist
/// @send PlaylistSelect: $PlaylistSelectMessage
/// @openapi message PlaylistSelect
/// name: playlist:select
#[allow(dead_code)]
fn send_playlist_select() {}

/// @channel /api/ws
/// Advance to the next item.
/// Honors the playlist loop mode when the end is reached.
/// @tag playlist
/// @send PlaylistAdvance: $PlaylistAdvanceMessage
/// @openapi message PlaylistAdvance
/// name: playlist:advance
#[allow(dead_code)]
fn send_playlist_advance() {}

/// @channel /api/ws
/// Report an item error.
/// Marks the item failed so it can be retried or skipped.
/// @tag playlist
/// @send PlaylistItemError: $PlaylistItemErrorMessage
/// @openapi message PlaylistItemError
/// name: playlist:item:error
#[allow(dead_code)]
fn send_playlist_item_error() {}

/// @channel /api/ws
/// Stamp an item's duration.
/// Known durations keep seeks and the progress bar exact.
/// @tag playlist
/// @send PlaylistItemDuration: $PlaylistItemDurationMessage
/// @openapi message PlaylistItemDuration
/// name: playlist:item:duration
#[allow(dead_code)]
fn send_playlist_item_duration() {}

/// @channel /api/ws
/// Stamp an item's title.
/// Display names from the player override the probed fallback.
/// @tag playlist
/// @send PlaylistItemTitle: $PlaylistItemTitleMessage
/// @openapi message PlaylistItemTitle
/// name: playlist:item:title
#[allow(dead_code)]
fn send_playlist_item_title() {}

/// @channel /api/ws
/// Preview a URL without queueing it.
/// Runs resolve and probe, answers with playlist:preview:result.
/// @tag playlist
/// @send PlaylistPreview: $PlaylistPreviewMessage
/// @openapi message PlaylistPreview
/// name: playlist:preview
#[allow(dead_code)]
fn send_playlist_preview() {}

/// @channel /api/ws
/// Join a room.
/// Authenticates as owner, member, or guest; answers with room:snapshot
/// or room:join:rejected.
/// @tag room
/// @send RoomJoin: $RoomJoinMessage
/// @openapi message RoomJoin
/// name: room:join
#[allow(dead_code)]
fn send_room_join() {}

/// @channel /api/ws
/// Delete a room over the socket.
/// Owner or admin only; fans out room:deleted before the room goes away.
/// @tag room
/// @send RoomDelete: $RoomDeleteMessage
/// @openapi message RoomDelete
/// name: room:delete
#[allow(dead_code)]
fn send_room_delete() {}

/// @channel /api/ws
/// Receive the full room snapshot.
/// Sent on join and after every mutation; the client replaces its state.
/// @tag room
/// @receive RoomSnapshot: $RoomSnapshotMessage
/// @openapi message RoomSnapshot
/// name: room:snapshot
#[allow(dead_code)]
fn receive_room_snapshot() {}

/// @channel /api/ws
/// Receive a room structure-change notice.
/// Emitted whenever the structural revision moves.
/// @tag room
/// @receive RoomControl: $RoomControlMessage
/// @openapi message RoomControl
/// name: room:control
#[allow(dead_code)]
fn receive_room_control() {}

/// @channel /api/ws
/// Receive the room-gone notice.
/// The room was deleted; the client leaves the socket.
/// @tag room
/// @receive RoomDeleted: $RoomDeletedMessage
/// @openapi message RoomDeleted
/// name: room:deleted
#[allow(dead_code)]
fn receive_room_deleted() {}

/// @channel /api/ws
/// Receive a join rejection.
/// Wrong password, unknown room, or a failed admission check.
/// @tag room
/// @receive RoomJoinRejected: $RoomJoinRejectedMessage
/// @openapi message RoomJoinRejected
/// name: room:join:rejected
#[allow(dead_code)]
fn receive_room_join_rejected() {}

/// @channel /api/ws
/// Receive an admission change.
/// Password or default-role updates the join gate.
/// @tag room
/// @receive AdmissionChanged: $AdmissionChangedMessage
/// @openapi message AdmissionChanged
/// name: room:admission:changed
#[allow(dead_code)]
fn receive_room_admission_changed() {}

/// @channel /api/ws
/// Receive session capabilities.
/// Tells the client what this session may do (viewer token included).
/// @tag session
/// @receive SessionCapabilities: $SessionCapabilitiesMessage
/// @openapi message SessionCapabilities
/// name: session:capabilities
#[allow(dead_code)]
fn receive_session_capabilities() {}

/// @channel /api/ws
/// Receive the session clock.
/// Server wall-clock anchor for presence staleness and heartbeat timing.
/// @tag session
/// @receive SessionClock: $SessionClockMessage
/// @openapi message SessionClock
/// name: session:clock
#[allow(dead_code)]
fn receive_session_clock() {}

/// @channel /api/ws
/// Receive the room presence batch.
/// One entry per participant; stale entries dim, missing ones drop.
/// @tag presence
/// @receive PresenceBatch: $PresenceBatchMessage
/// @openapi message PresenceBatch
/// name: presence:batch
#[allow(dead_code)]
fn receive_presence_batch() {}

/// @channel /api/ws
/// Receive a room error.
/// A mutation the server refused; the client keeps its state.
/// @tag room
/// @receive RoomError: $RoomErrorMessage
/// @openapi message RoomError
/// name: room:error
#[allow(dead_code)]
fn receive_room_error() {}

/// @channel /api/ws
/// Receive a URL probe result.
/// The verdict for an earlier playlist:preview, with item previews.
/// @tag playlist
/// @receive PreviewResult: $PreviewResultMessage
/// @openapi message PreviewResult
/// name: playlist:preview:result
#[allow(dead_code)]
fn receive_playlist_preview_result() {}

/// @channel /api/ws
/// Receive a playlist import result.
/// The items an earlier playlist:import expanded to, with per-entry issues.
/// @tag playlist
/// @receive ImportResult: $ImportResultMessage
/// @openapi message ImportResult
/// name: playlist:import:result
#[allow(dead_code)]
fn receive_playlist_import_result() {}

/// @channel /api/ws
/// Read a byte range of a provider-held file.
/// Answered with the requested chunk or an error.
/// @tag local-media
/// @receive LocalMediaRead: $LocalMediaReadMessage
/// @openapi message LocalMediaRead
/// name: local-media:read
#[allow(dead_code)]
fn receive_local_media_read() {}

/// @channel /api/ws
/// Receive a local-file readiness reply.
/// Confirms the provider registered the announced file.
/// @tag local-media
/// @receive LocalMediaReadyReply: $LocalMediaReadyReplyMessage
/// @openapi message LocalMediaReadyReply
/// name: local-media:ready
#[allow(dead_code)]
fn receive_local_media_ready() {}

/// @channel /api/ws
/// Receive a WebRTC signal.
/// Offer, answer, or ICE candidate from the peer.
/// @tag local-media
/// @receive LocalMediaSignalReceive: $LocalMediaSignalReceiveMessage
/// @openapi message LocalMediaSignalReceive
/// name: local-media:webrtc:signal
#[allow(dead_code)]
fn receive_local_media_webrtc_signal() {}
