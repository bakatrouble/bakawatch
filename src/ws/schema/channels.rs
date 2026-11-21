//! The `/api/ws` channel for the AsyncAPI document. oas-forge reads the doc blocks below
//! (`build.rs` regenerates the document on every build); nothing here runs.

#![allow(dead_code)]

/// @asyncapi
/// asyncapi: 3.1.0
/// info: { title: bakasync WebSocket API, version: 0.1.0, description: "The room WebSocket: one socket per room page, all messages in both directions." }
/// servers:
///   homelab: { host: 127.0.0.1:3000, protocol: ws, description: "Single-node homelab deploy. Use wss behind TLS." }
fn asyncapi_root() {}

/// @channel presence /api/ws
/// Broadcast your presence state to the room.
/// Heartbeat carry: time, paused, loading — staleness dims the viewer entry.
/// @tag presence
/// @send ParticipantUpdate: $ParticipantUpdateMessage
/// @openapi message ParticipantUpdate
/// name: participant:update
fn send_participant_update() {}

/// @channel presence /api/ws
/// Broadcast a seek-bar probe while scrubbing.
/// Live position preview; cleared on release, never moves playback.
/// @tag presence
/// @send SeekPreview: $SeekPreviewMessage
/// @openapi message SeekPreview
/// name: seek:preview
fn send_seek_preview() {}

/// @channel presence /api/ws
/// Advertise viewer media preferences.
/// Quality and source choices the provider adapts to.
/// @tag presence
/// @send ViewerMediaPreferences: $ViewerMediaPreferencesMessage
/// @openapi message ViewerMediaPreferences
/// name: viewer:media:preferences
fn send_viewer_media_preferences() {}

/// @channel local-media /api/ws
/// Upload a local file chunk.
/// Binary chunk for a provider-held file, addressed by local media id.
/// @tag local-media
/// @send LocalMediaChunk: $LocalMediaChunkMessage
/// @openapi message LocalMediaChunk
/// name: local-media:chunk
fn send_local_media_chunk() {}

/// @channel local-media /api/ws
/// Announce a local file is ready.
/// Carries name, size, and content type so others can queue it.
/// @tag local-media
/// @send LocalMediaReady: $LocalMediaReadyMessage
/// @openapi message LocalMediaReady
/// name: local-media:ready
fn send_local_media_ready() {}

/// @channel local-media /api/ws
/// Publish local ABR renditions.
/// One entry per variant with size and optional display name.
/// @tag local-media
/// @send AbrPublish: $AbrPublishMessage
/// @openapi message AbrPublish
/// name: local-media:abr:publish
fn send_local_media_abr_publish() {}

/// @channel local-media /api/ws
/// Ask the provider to re-mint a viewer token.
/// Refreshes an expired capability without rejoining.
/// @tag local-media
/// @send ViewerRemint: $ViewerRemintMessage
/// @openapi message ViewerRemint
/// name: viewer:remint
fn send_viewer_remint() {}

/// @channel local-media /api/ws
/// Exchange a WebRTC signal with a peer.
/// Offer, answer, or ICE candidate routed by target user.
/// @tag local-media
/// @send LocalMediaSignal: $LocalMediaSignalMessage
/// @openapi message LocalMediaSignal
/// name: local-media:webrtc:signal
fn send_local_media_webrtc_signal() {}

/// @channel playback /api/ws
/// Resume playback.
/// Reanchors from the projected playhead; bumps generation.
/// @tag playback
/// @send PlaybackPlay: $PlaybackPlayMessage
/// @openapi message PlaybackPlay
/// name: playback:play
fn send_playback_play() {}

/// @channel playback /api/ws
/// Pause playback.
/// Reanchors from the projected playhead; bumps generation.
/// @tag playback
/// @send PlaybackPause: $PlaybackPauseMessage
/// @openapi message PlaybackPause
/// name: playback:pause
fn send_playback_pause() {}

/// @channel playback /api/ws
/// Seek to a timestamp.
/// Clamped to the item duration; serverNowMs never moves backwards.
/// @tag playback
/// @send PlaybackSeek: $PlaybackSeekMessage
/// @openapi message PlaybackSeek
/// name: playback:seek
fn send_playback_seek() {}

/// @channel playback /api/ws
/// Set the playback rate.
/// Applies to the anchor; the projected playhead follows.
/// @tag playback
/// @send PlaybackRate: $PlaybackRateMessage
/// @openapi message PlaybackRate
/// name: playback:rate
fn send_playback_rate() {}

/// @channel playback /api/ws
/// Set the video loop mode.
/// One of off, once, always.
/// @tag playback
/// @send PlaybackLoopVideo: $PlaybackLoopVideoMessage
/// @openapi message PlaybackLoopVideo
/// name: playback:loop:video
fn send_playback_loop_video() {}

/// @channel playback /api/ws
/// Set the playlist loop mode.
/// One of off, once, always.
/// @tag playback
/// @send PlaybackLoopPlaylist: $PlaybackLoopPlaylistMessage
/// @openapi message PlaybackLoopPlaylist
/// name: playback:loop:playlist
fn send_playback_loop_playlist() {}

/// @channel playlist /api/ws
/// Queue a URL.
/// Resolves and probes the target, then appends it to the playlist.
/// @tag playlist
/// @send PlaylistAddUrl: $PlaylistAddUrlMessage
/// @openapi message PlaylistAddUrl
/// name: playlist:add:url
fn send_playlist_add_url() {}

/// @channel playlist /api/ws
/// Queue a provider-held local file.
/// The file must have been announced with local-media:ready.
/// @tag playlist
/// @send PlaylistAddLocal: $PlaylistAddLocalMessage
/// @openapi message PlaylistAddLocal
/// name: playlist:add:local
fn send_playlist_add_local() {}

/// @channel playlist /api/ws
/// Jump the playlist to an item.
/// Reanchors playback at the item start.
/// @tag playlist
/// @send PlaylistSelect: $PlaylistSelectMessage
/// @openapi message PlaylistSelect
/// name: playlist:select
fn send_playlist_select() {}

/// @channel playlist /api/ws
/// Advance to the next item.
/// Honors the playlist loop mode when the end is reached.
/// @tag playlist
/// @send PlaylistAdvance: $PlaylistAdvanceMessage
/// @openapi message PlaylistAdvance
/// name: playlist:advance
fn send_playlist_advance() {}

/// @channel playlist /api/ws
/// Move an item within the playlist.
/// The current index tracks the move.
/// @tag playlist
/// @send PlaylistReorder: $PlaylistReorderMessage
/// @openapi message PlaylistReorder
/// name: playlist:reorder
fn send_playlist_reorder() {}

/// @channel playlist /api/ws
/// Rename a playlist item.
/// Display names from the room win over probed titles.
/// @tag playlist
/// @send PlaylistRename: $PlaylistRenameMessage
/// @openapi message PlaylistRename
/// name: playlist:rename
fn send_playlist_rename() {}

/// @channel playlist /api/ws
/// Remove an item from the playlist.
/// Playing-item removal advances; the index re-bases.
/// @tag playlist
/// @send PlaylistRemove: $PlaylistRemoveMessage
/// @openapi message PlaylistRemove
/// name: playlist:remove
fn send_playlist_remove() {}

/// @channel playlist /api/ws
/// Retry a failed item.
/// Re-runs resolve and probe for an item stuck in error.
/// @tag playlist
/// @send PlaylistRetry: $PlaylistRetryMessage
/// @openapi message PlaylistRetry
/// name: playlist:retry
fn send_playlist_retry() {}

/// @channel playlist /api/ws
/// Report an item error.
/// Marks the item failed so it can be retried or skipped.
/// @tag playlist
/// @send PlaylistItemError: $PlaylistItemErrorMessage
/// @openapi message PlaylistItemError
/// name: playlist:item:error
fn send_playlist_item_error() {}

/// @channel playlist /api/ws
/// Stamp an item's duration.
/// Known durations keep seeks and the progress bar exact.
/// @tag playlist
/// @send PlaylistItemDuration: $PlaylistItemDurationMessage
/// @openapi message PlaylistItemDuration
/// name: playlist:item:duration
fn send_playlist_item_duration() {}

/// @channel playlist /api/ws
/// Stamp an item's title.
/// Display names from the player override the probed fallback.
/// @tag playlist
/// @send PlaylistItemTitle: $PlaylistItemTitleMessage
/// @openapi message PlaylistItemTitle
/// name: playlist:item:title
fn send_playlist_item_title() {}

/// @channel playlist /api/ws
/// Preview a URL without queueing it.
/// Runs resolve and probe, answers with playlist:preview:result.
/// @tag playlist
/// @send PlaylistPreview: $PlaylistPreviewMessage
/// @openapi message PlaylistPreview
/// name: playlist:preview
fn send_playlist_preview() {}

/// @channel playlist /api/ws
/// Import a playlist URL.
/// Expands it into items, answers with playlist:import:result.
/// @tag playlist
/// @send PlaylistImport: $PlaylistImportMessage
/// @openapi message PlaylistImport
/// name: playlist:import
fn send_playlist_import() {}

/// @channel room /api/ws
/// Join a room.
/// Authenticates as owner, member, or guest; answers with room:snapshot
/// or room:join:rejected.
/// @tag room
/// @send RoomJoin: $RoomJoinMessage
/// @openapi message RoomJoin
/// name: room:join
fn send_room_join() {}

/// @channel room /api/ws
/// Delete a room over the socket.
/// Owner or admin only; fans out room:deleted before the room goes away.
/// @tag room
/// @send RoomDelete: $RoomDeleteMessage
/// @openapi message RoomDelete
/// name: room:delete
fn send_room_delete() {}

/// @channel room /api/ws
/// Set the room join password.
/// New joins must present it; joined viewers stay.
/// @tag room
/// @send RoomPasswordSet: $RoomPasswordSetMessage
/// @openapi message RoomPasswordSet
/// name: room:password:set
fn send_room_password_set() {}

/// @channel room /api/ws
/// Clear the room join password.
/// The room becomes open; joined viewers stay.
/// @tag room
/// @send RoomPasswordClear: $RoomPasswordClearMessage
/// @openapi message RoomPasswordClear
/// name: room:password:clear
fn send_room_password_clear() {}

/// @channel room /api/ws
/// Set the role newcomers join with.
/// Either guest or moderator.
/// @tag room
/// @send RoomDefaultRoleSet: $RoomDefaultRoleSetMessage
/// @openapi message RoomDefaultRoleSet
/// name: room:default-role:set
fn send_room_default_role_set() {}

/// @channel room /api/ws
/// Toggle YouTube-iframe playback for the room.
/// Switches the player between native and iframe embedding.
/// @tag room
/// @send RoomYoutubeIframeSet: $RoomYoutubeIframeSetMessage
/// @openapi message RoomYoutubeIframeSet
/// name: room:youtube-iframe:set
fn send_room_youtube_iframe_set() {}

/// @channel room /api/ws
/// Set the room display name.
/// Shown in the room header and the owned-rooms list.
/// @tag room
/// @send RoomDisplayNameSet: $RoomDisplayNameSetMessage
/// @openapi message RoomDisplayNameSet
/// name: room:display-name:set
fn send_room_display_name_set() {}

/// @channel room /api/ws
/// Rename the room slug.
/// Viewers on the old slug stop resolving once it moves.
/// @tag room
/// @send RoomSlugSet: $RoomSlugSetMessage
/// @openapi message RoomSlugSet
/// name: room:slug:set
fn send_room_slug_set() {}

/// @channel room /api/ws
/// Change a participant's role.
/// Owner to moderator/guest; fans out the new role.
/// @tag room
/// @send ParticipantRoleUpdate: $ParticipantRoleUpdateMessage
/// @openapi message ParticipantRoleUpdate
/// name: participant:role:update
fn send_participant_role_update() {}

/// @channel room /api/ws
/// Receive the full room snapshot.
/// Sent on join and after every mutation; the client replaces its state.
/// @tag room
/// @receive RoomSnapshot: $RoomSnapshotMessage
/// @openapi message RoomSnapshot
/// name: room:snapshot
fn receive_room_snapshot() {}

/// @channel room /api/ws
/// Receive a room structure-change notice.
/// Emitted whenever the structural revision moves.
/// @tag room
/// @receive RoomControl: $RoomControlMessage
/// @openapi message RoomControl
/// name: room:control
fn receive_room_control() {}

/// @channel room /api/ws
/// Receive the room-gone notice.
/// The room was deleted; the client leaves the socket.
/// @tag room
/// @receive RoomDeleted: $RoomDeletedMessage
/// @openapi message RoomDeleted
/// name: room:deleted
fn receive_room_deleted() {}

/// @channel room /api/ws
/// Receive a join rejection.
/// Wrong password, unknown room, or a failed admission check.
/// @tag room
/// @receive RoomJoinRejected: $RoomJoinRejectedMessage
/// @openapi message RoomJoinRejected
/// name: room:join:rejected
fn receive_room_join_rejected() {}

/// @channel room /api/ws
/// Receive an admission change.
/// Password or default-role updates the join gate.
/// @tag room
/// @receive AdmissionChanged: $AdmissionChangedMessage
/// @openapi message AdmissionChanged
/// name: room:admission:changed
fn receive_room_admission_changed() {}

/// @channel session /api/ws
/// Receive session capabilities.
/// Tells the client what this session may do (viewer token included).
/// @tag session
/// @receive SessionCapabilities: $SessionCapabilitiesMessage
/// @openapi message SessionCapabilities
/// name: session:capabilities
fn receive_session_capabilities() {}

/// @channel session /api/ws
/// Receive the session clock.
/// Server wall-clock anchor for presence staleness and heartbeat timing.
/// @tag session
/// @receive SessionClock: $SessionClockMessage
/// @openapi message SessionClock
/// name: session:clock
fn receive_session_clock() {}

/// @channel presence /api/ws
/// Receive the room presence batch.
/// One entry per participant; stale entries dim, missing ones drop.
/// @tag presence
/// @receive PresenceBatch: $PresenceBatchMessage
/// @openapi message PresenceBatch
/// name: presence:batch
fn receive_presence_batch() {}

/// @channel room /api/ws
/// Receive a room error.
/// A mutation the server refused; the client keeps its state.
/// @tag room
/// @receive RoomError: $RoomErrorMessage
/// @openapi message RoomError
/// name: room:error
fn receive_room_error() {}

/// @channel playlist /api/ws
/// Receive a URL probe result.
/// The verdict for an earlier playlist:preview, with item previews.
/// @tag playlist
/// @receive PreviewResult: $PreviewResultMessage
/// @openapi message PreviewResult
/// name: playlist:preview:result
fn receive_playlist_preview_result() {}

/// @channel playlist /api/ws
/// Receive a playlist import result.
/// The items an earlier playlist:import expanded to, with per-entry issues.
/// @tag playlist
/// @receive ImportResult: $ImportResultMessage
/// @openapi message ImportResult
/// name: playlist:import:result
fn receive_playlist_import_result() {}

/// @channel local-media /api/ws
/// Read a byte range of a provider-held file.
/// Answered with the requested chunk or an error.
/// @tag local-media
/// @receive LocalMediaRead: $LocalMediaReadMessage
/// @openapi message LocalMediaRead
/// name: local-media:read
fn receive_local_media_read() {}

/// @channel local-media /api/ws
/// Receive a local-file readiness reply.
/// Confirms the provider registered the announced file.
/// @tag local-media
/// @receive LocalMediaReadyReply: $LocalMediaReadyReplyMessage
/// @openapi message LocalMediaReadyReply
/// name: local-media:ready
fn receive_local_media_ready() {}

/// @channel local-media /api/ws
/// Receive a WebRTC signal.
/// Offer, answer, or ICE candidate from the peer.
/// @tag local-media
/// @receive LocalMediaSignalReceive: $LocalMediaSignalReceiveMessage
/// @openapi message LocalMediaSignalReceive
/// name: local-media:webrtc:signal
fn receive_local_media_webrtc_signal() {}
