//! The `/api/ws` channel for the AsyncAPI document. oas-forge reads the doc blocks below
//! (`build.rs` regenerates the document on every build); nothing here runs.

#![allow(dead_code)]

/// @asyncapi
/// asyncapi: 3.1.0
/// info: { title: bakasync WebSocket API, version: 0.1.0 }
/// servers:
///   homelab: { host: 127.0.0.1:3000, protocol: ws, description: "Single-node homelab deploy. Use wss behind TLS." }
fn asyncapi_root() {}

/// @channel /api/ws
/// description: "The room WebSocket: one socket per room page, all messages in both directions."
fn room_socket() {}

/// @channel /api/ws
/// @send ParticipantUpdate: $ParticipantUpdateMessage
/// @openapi message ParticipantUpdate
/// name: participant:update
fn send_participant_update() {}

/// @channel /api/ws
/// @send SeekPreview: $SeekPreviewMessage
/// @openapi message SeekPreview
/// name: seek:preview
fn send_seek_preview() {}

/// @channel /api/ws
/// @send ViewerMediaPreferences: $ViewerMediaPreferencesMessage
/// @openapi message ViewerMediaPreferences
/// name: viewer:media:preferences
fn send_viewer_media_preferences() {}

/// @channel /api/ws
/// @send LocalMediaChunk: $LocalMediaChunkMessage
/// @openapi message LocalMediaChunk
/// name: local-media:chunk
fn send_local_media_chunk() {}

/// @channel /api/ws
/// @send LocalMediaReady: $LocalMediaReadyMessage
/// @openapi message LocalMediaReady
/// name: local-media:ready
fn send_local_media_ready() {}

/// @channel /api/ws
/// @send AbrPublish: $AbrPublishMessage
/// @openapi message AbrPublish
/// name: local-media:abr:publish
fn send_local_media_abr_publish() {}

/// @channel /api/ws
/// @send ViewerRemint: $ViewerRemintMessage
/// @openapi message ViewerRemint
/// name: viewer:remint
fn send_viewer_remint() {}

/// @channel /api/ws
/// @send LocalMediaSignal: $LocalMediaSignalMessage
/// @openapi message LocalMediaSignal
/// name: local-media:webrtc:signal
fn send_local_media_webrtc_signal() {}

/// @channel /api/ws
/// @send WebrtcSignalLegacy: $WebrtcSignalLegacyMessage
/// @openapi message WebrtcSignalLegacy
/// name: webrtc:signal
fn send_webrtc_signal() {}

/// @channel /api/ws
/// @send PlaybackPlay: $PlaybackPlayMessage
/// @openapi message PlaybackPlay
/// name: playback:play
fn send_playback_play() {}

/// @channel /api/ws
/// @send PlaybackPause: $PlaybackPauseMessage
/// @openapi message PlaybackPause
/// name: playback:pause
fn send_playback_pause() {}

/// @channel /api/ws
/// @send PlaybackSeek: $PlaybackSeekMessage
/// @openapi message PlaybackSeek
/// name: playback:seek
fn send_playback_seek() {}

/// @channel /api/ws
/// @send PlaybackRate: $PlaybackRateMessage
/// @openapi message PlaybackRate
/// name: playback:rate
fn send_playback_rate() {}

/// @channel /api/ws
/// @send PlaybackLoopVideo: $PlaybackLoopVideoMessage
/// @openapi message PlaybackLoopVideo
/// name: playback:loop:video
fn send_playback_loop_video() {}

/// @channel /api/ws
/// @send PlaybackLoopPlaylist: $PlaybackLoopPlaylistMessage
/// @openapi message PlaybackLoopPlaylist
/// name: playback:loop:playlist
fn send_playback_loop_playlist() {}

/// @channel /api/ws
/// @send PlaylistAddUrl: $PlaylistAddUrlMessage
/// @openapi message PlaylistAddUrl
/// name: playlist:add:url
fn send_playlist_add_url() {}

/// @channel /api/ws
/// @send PlaylistAddLocal: $PlaylistAddLocalMessage
/// @openapi message PlaylistAddLocal
/// name: playlist:add:local
fn send_playlist_add_local() {}

/// @channel /api/ws
/// @send PlaylistSelect: $PlaylistSelectMessage
/// @openapi message PlaylistSelect
/// name: playlist:select
fn send_playlist_select() {}

/// @channel /api/ws
/// @send PlaylistAdvance: $PlaylistAdvanceMessage
/// @openapi message PlaylistAdvance
/// name: playlist:advance
fn send_playlist_advance() {}

/// @channel /api/ws
/// @send PlaylistReorder: $PlaylistReorderMessage
/// @openapi message PlaylistReorder
/// name: playlist:reorder
fn send_playlist_reorder() {}

/// @channel /api/ws
/// @send PlaylistRename: $PlaylistRenameMessage
/// @openapi message PlaylistRename
/// name: playlist:rename
fn send_playlist_rename() {}

/// @channel /api/ws
/// @send PlaylistRemove: $PlaylistRemoveMessage
/// @openapi message PlaylistRemove
/// name: playlist:remove
fn send_playlist_remove() {}

/// @channel /api/ws
/// @send PlaylistRetry: $PlaylistRetryMessage
/// @openapi message PlaylistRetry
/// name: playlist:retry
fn send_playlist_retry() {}

/// @channel /api/ws
/// @send PlaylistItemError: $PlaylistItemErrorMessage
/// @openapi message PlaylistItemError
/// name: playlist:item:error
fn send_playlist_item_error() {}

/// @channel /api/ws
/// @send PlaylistItemDuration: $PlaylistItemDurationMessage
/// @openapi message PlaylistItemDuration
/// name: playlist:item:duration
fn send_playlist_item_duration() {}

/// @channel /api/ws
/// @send PlaylistItemTitle: $PlaylistItemTitleMessage
/// @openapi message PlaylistItemTitle
/// name: playlist:item:title
fn send_playlist_item_title() {}

/// @channel /api/ws
/// @send PlaylistPreview: $PlaylistPreviewMessage
/// @openapi message PlaylistPreview
/// name: playlist:preview
fn send_playlist_preview() {}

/// @channel /api/ws
/// @send PlaylistImport: $PlaylistImportMessage
/// @openapi message PlaylistImport
/// name: playlist:import
fn send_playlist_import() {}

/// @channel /api/ws
/// @send RoomJoin: $RoomJoinMessage
/// @openapi message RoomJoin
/// name: room:join
fn send_room_join() {}

/// @channel /api/ws
/// @send RoomDelete: $RoomDeleteMessage
/// @openapi message RoomDelete
/// name: room:delete
fn send_room_delete() {}

/// @channel /api/ws
/// @send RoomPasswordSet: $RoomPasswordSetMessage
/// @openapi message RoomPasswordSet
/// name: room:password:set
fn send_room_password_set() {}

/// @channel /api/ws
/// @send RoomPasswordClear: $RoomPasswordClearMessage
/// @openapi message RoomPasswordClear
/// name: room:password:clear
fn send_room_password_clear() {}

/// @channel /api/ws
/// @send RoomDefaultRoleSet: $RoomDefaultRoleSetMessage
/// @openapi message RoomDefaultRoleSet
/// name: room:default-role:set
fn send_room_default_role_set() {}

/// @channel /api/ws
/// @send RoomYoutubeIframeSet: $RoomYoutubeIframeSetMessage
/// @openapi message RoomYoutubeIframeSet
/// name: room:youtube-iframe:set
fn send_room_youtube_iframe_set() {}

/// @channel /api/ws
/// @send RoomDisplayNameSet: $RoomDisplayNameSetMessage
/// @openapi message RoomDisplayNameSet
/// name: room:display-name:set
fn send_room_display_name_set() {}

/// @channel /api/ws
/// @send RoomSlugSet: $RoomSlugSetMessage
/// @openapi message RoomSlugSet
/// name: room:slug:set
fn send_room_slug_set() {}

/// @channel /api/ws
/// @send ParticipantRoleUpdate: $ParticipantRoleUpdateMessage
/// @openapi message ParticipantRoleUpdate
/// name: participant:role:update
fn send_participant_role_update() {}

/// @channel /api/ws
/// @receive RoomSnapshot: $RoomSnapshotMessage
/// @openapi message RoomSnapshot
/// name: room:snapshot
fn receive_room_snapshot() {}

/// @channel /api/ws
/// @receive RoomState: $RoomStateMessage
/// @openapi message RoomState
/// name: room:state
fn receive_room_state() {}

/// @channel /api/ws
/// @receive RoomControl: $RoomControlMessage
/// @openapi message RoomControl
/// name: room:control
fn receive_room_control() {}

/// @channel /api/ws
/// @receive RoomDeleted: $RoomDeletedMessage
/// @openapi message RoomDeleted
/// name: room:deleted
fn receive_room_deleted() {}

/// @channel /api/ws
/// @receive RoomJoinRejected: $RoomJoinRejectedMessage
/// @openapi message RoomJoinRejected
/// name: room:join:rejected
fn receive_room_join_rejected() {}

/// @channel /api/ws
/// @receive AdmissionChanged: $AdmissionChangedMessage
/// @openapi message AdmissionChanged
/// name: room:admission:changed
fn receive_room_admission_changed() {}

/// @channel /api/ws
/// @receive SessionCapabilities: $SessionCapabilitiesMessage
/// @openapi message SessionCapabilities
/// name: session:capabilities
fn receive_session_capabilities() {}

/// @channel /api/ws
/// @receive SessionClock: $SessionClockMessage
/// @openapi message SessionClock
/// name: session:clock
fn receive_session_clock() {}

/// @channel /api/ws
/// @receive PresenceBatch: $PresenceBatchMessage
/// @openapi message PresenceBatch
/// name: presence:batch
fn receive_presence_batch() {}

/// @channel /api/ws
/// @receive RoomError: $RoomErrorMessage
/// @openapi message RoomError
/// name: room:error
fn receive_room_error() {}

/// @channel /api/ws
/// @receive PreviewResult: $PreviewResultMessage
/// @openapi message PreviewResult
/// name: playlist:preview:result
fn receive_playlist_preview_result() {}

/// @channel /api/ws
/// @receive ImportResult: $ImportResultMessage
/// @openapi message ImportResult
/// name: playlist:import:result
fn receive_playlist_import_result() {}

/// @channel /api/ws
/// @receive LocalMediaRead: $LocalMediaReadMessage
/// @openapi message LocalMediaRead
/// name: local-media:read
fn receive_local_media_read() {}

/// @channel /api/ws
/// @receive LocalMediaReadyReply: $LocalMediaReadyReplyMessage
/// @openapi message LocalMediaReadyReply
/// name: local-media:ready
fn receive_local_media_ready() {}

/// @channel /api/ws
/// @receive LocalMediaSignalReceive: $LocalMediaSignalReceiveMessage
/// @openapi message LocalMediaSignalReceive
/// name: local-media:webrtc:signal
fn receive_local_media_webrtc_signal() {}
