//! Emit JSON Schemas for every WS message into `docs/asyncapi/schemas/`.
//!
//! Run: `cargo run --example export_ws_schemas`
//! Reads nothing, changes no behavior; it only writes the schema files that
//! `docs/asyncapi/build.mjs` assembles into `asyncapi.yaml`.
//!
//! Each schema is flat (`type`, `requestId?`, `sourceUserId?`, …fields
//! inline). The `description` comes from the Rust doc comments via schemars;
//! the example only pins the `type` const and the display `title`.

use bakasync::ws_schema::{
    AbrPublishMessage, AdmissionChangedMessage, ImportResultMessage, LocalMediaChunkMessage,
    LocalMediaReadMessage, LocalMediaReadyMessage, LocalMediaReadyReplyMessage,
    LocalMediaSignalMessage, LocalMediaSignalReceiveMessage, ParticipantRoleUpdateMessage,
    ParticipantUpdateMessage, PlaybackLoopPlaylistMessage, PlaybackLoopVideoMessage,
    PlaybackPauseMessage, PlaybackPlayMessage, PlaybackRateMessage, PlaybackSeekMessage,
    PlaylistAddLocalMessage, PlaylistAddUrlMessage, PlaylistAdvanceMessage, PlaylistImportMessage,
    PlaylistItemDurationMessage, PlaylistItemErrorMessage, PlaylistItemTitleMessage,
    PlaylistPreviewMessage, PlaylistRemoveMessage, PlaylistRenameMessage, PlaylistReorderMessage,
    PlaylistRetryMessage, PlaylistSelectMessage, PresenceBatchMessage, PreviewResultMessage,
    RoomControlMessage, RoomDefaultRoleSetMessage, RoomDeleteMessage, RoomDeletedMessage,
    RoomDisplayNameSetMessage, RoomErrorMessage, RoomJoinMessage, RoomJoinRejectedMessage,
    RoomPasswordClearMessage, RoomPasswordSetMessage, RoomSlugSetMessage, RoomSnapshotMessage,
    RoomStateMessage, RoomYoutubeIframeSetMessage, SeekPreviewMessage, SessionCapabilitiesMessage,
    SessionClockMessage, ViewerMediaPreferencesMessage, ViewerRemintMessage,
    WebrtcSignalLegacyMessage,
};
use std::path::PathBuf;

fn main() {
    let dir: PathBuf = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/asyncapi/schemas");
    std::fs::create_dir_all(&dir).expect("create schemas dir");
    // (file stem, schema, fixed `type` value, display title)
    let cases: [(&str, schemars::Schema, &str, &str); 52] = [
        (
            "room-join",
            schemars::schema_for!(RoomJoinMessage),
            "room:join",
            "room:join envelope (C2S)",
        ),
        (
            "room-delete",
            schemars::schema_for!(RoomDeleteMessage),
            "room:delete",
            "room:delete envelope (C2S)",
        ),
        (
            "room-password-set",
            schemars::schema_for!(RoomPasswordSetMessage),
            "room:password:set",
            "room:password:set envelope (C2S)",
        ),
        (
            "room-password-clear",
            schemars::schema_for!(RoomPasswordClearMessage),
            "room:password:clear",
            "room:password:clear envelope (C2S)",
        ),
        (
            "room-default-role-set",
            schemars::schema_for!(RoomDefaultRoleSetMessage),
            "room:default-role:set",
            "room:default-role:set envelope (C2S)",
        ),
        (
            "participant-role-update",
            schemars::schema_for!(ParticipantRoleUpdateMessage),
            "participant:role:update",
            "participant:role:update envelope (C2S)",
        ),
        (
            "room-youtube-iframe-set",
            schemars::schema_for!(RoomYoutubeIframeSetMessage),
            "room:youtube-iframe:set",
            "room:youtube-iframe:set envelope (C2S)",
        ),
        (
            "room-display-name-set",
            schemars::schema_for!(RoomDisplayNameSetMessage),
            "room:display-name:set",
            "room:display-name:set envelope (C2S)",
        ),
        (
            "room-slug-set",
            schemars::schema_for!(RoomSlugSetMessage),
            "room:slug:set",
            "room:slug:set envelope (C2S)",
        ),
        (
            "playback-play",
            schemars::schema_for!(PlaybackPlayMessage),
            "playback:play",
            "playback:play envelope (C2S)",
        ),
        (
            "playback-pause",
            schemars::schema_for!(PlaybackPauseMessage),
            "playback:pause",
            "playback:pause envelope (C2S)",
        ),
        (
            "playback-seek",
            schemars::schema_for!(PlaybackSeekMessage),
            "playback:seek",
            "playback:seek envelope (C2S)",
        ),
        (
            "playback-rate",
            schemars::schema_for!(PlaybackRateMessage),
            "playback:rate",
            "playback:rate envelope (C2S)",
        ),
        (
            "playback-loop-video",
            schemars::schema_for!(PlaybackLoopVideoMessage),
            "playback:loop:video",
            "playback:loop:video envelope (C2S)",
        ),
        (
            "playback-loop-playlist",
            schemars::schema_for!(PlaybackLoopPlaylistMessage),
            "playback:loop:playlist",
            "playback:loop:playlist envelope (C2S)",
        ),
        (
            "playlist-add-url",
            schemars::schema_for!(PlaylistAddUrlMessage),
            "playlist:add:url",
            "playlist:add:url envelope (C2S)",
        ),
        (
            "playlist-add-local",
            schemars::schema_for!(PlaylistAddLocalMessage),
            "playlist:add:local",
            "playlist:add:local envelope (C2S)",
        ),
        (
            "playlist-select",
            schemars::schema_for!(PlaylistSelectMessage),
            "playlist:select",
            "playlist:select envelope (C2S)",
        ),
        (
            "playlist-advance",
            schemars::schema_for!(PlaylistAdvanceMessage),
            "playlist:advance",
            "playlist:advance envelope (C2S)",
        ),
        (
            "playlist-reorder",
            schemars::schema_for!(PlaylistReorderMessage),
            "playlist:reorder",
            "playlist:reorder envelope (C2S)",
        ),
        (
            "playlist-rename",
            schemars::schema_for!(PlaylistRenameMessage),
            "playlist:rename",
            "playlist:rename envelope (C2S)",
        ),
        (
            "playlist-remove",
            schemars::schema_for!(PlaylistRemoveMessage),
            "playlist:remove",
            "playlist:remove envelope (C2S)",
        ),
        (
            "playlist-retry",
            schemars::schema_for!(PlaylistRetryMessage),
            "playlist:retry",
            "playlist:retry envelope (C2S)",
        ),
        (
            "playlist-item-title",
            schemars::schema_for!(PlaylistItemTitleMessage),
            "playlist:item:title",
            "playlist:item:title envelope (C2S)",
        ),
        (
            "playlist-item-duration",
            schemars::schema_for!(PlaylistItemDurationMessage),
            "playlist:item:duration",
            "playlist:item:duration envelope (C2S)",
        ),
        (
            "playlist-item-error",
            schemars::schema_for!(PlaylistItemErrorMessage),
            "playlist:item:error",
            "playlist:item:error envelope (C2S)",
        ),
        (
            "playlist-preview",
            schemars::schema_for!(PlaylistPreviewMessage),
            "playlist:preview",
            "playlist:preview envelope (C2S)",
        ),
        (
            "playlist-import",
            schemars::schema_for!(PlaylistImportMessage),
            "playlist:import",
            "playlist:import envelope (C2S)",
        ),
        (
            "participant-update",
            schemars::schema_for!(ParticipantUpdateMessage),
            "participant:update",
            "participant:update envelope (C2S)",
        ),
        (
            "seek-preview",
            schemars::schema_for!(SeekPreviewMessage),
            "seek:preview",
            "seek:preview envelope (C2S)",
        ),
        (
            "viewer-media-preferences",
            schemars::schema_for!(ViewerMediaPreferencesMessage),
            "viewer:media:preferences",
            "viewer:media:preferences envelope (C2S)",
        ),
        (
            "local-media-chunk",
            schemars::schema_for!(LocalMediaChunkMessage),
            "local-media:chunk",
            "local-media:chunk envelope (C2S)",
        ),
        (
            "local-media-ready",
            schemars::schema_for!(LocalMediaReadyMessage),
            "local-media:ready",
            "local-media:ready envelope (C2S)",
        ),
        (
            "local-media-abr-publish",
            schemars::schema_for!(AbrPublishMessage),
            "local-media:abr:publish",
            "local-media:abr:publish envelope (C2S)",
        ),
        (
            "viewer-remint",
            schemars::schema_for!(ViewerRemintMessage),
            "viewer:remint",
            "viewer:remint envelope (C2S)",
        ),
        (
            "local-media-webrtc-signal",
            schemars::schema_for!(LocalMediaSignalMessage),
            "local-media:webrtc:signal",
            "local-media:webrtc:signal envelope (C2S)",
        ),
        (
            "webrtc-signal",
            schemars::schema_for!(WebrtcSignalLegacyMessage),
            "webrtc:signal",
            "webrtc:signal envelope (C2S)",
        ),
        (
            "room-snapshot",
            schemars::schema_for!(RoomSnapshotMessage),
            "room:snapshot",
            "room:snapshot envelope (S2C)",
        ),
        (
            "room-state",
            schemars::schema_for!(RoomStateMessage),
            "room:state",
            "room:state envelope (S2C)",
        ),
        (
            "room-control",
            schemars::schema_for!(RoomControlMessage),
            "room:control",
            "room:control envelope (S2C)",
        ),
        (
            "room-deleted",
            schemars::schema_for!(RoomDeletedMessage),
            "room:deleted",
            "room:deleted envelope (S2C)",
        ),
        (
            "room-join-rejected",
            schemars::schema_for!(RoomJoinRejectedMessage),
            "room:join:rejected",
            "room:join:rejected envelope (S2C)",
        ),
        (
            "room-admission-changed",
            schemars::schema_for!(AdmissionChangedMessage),
            "room:admission:changed",
            "room:admission:changed envelope (S2C)",
        ),
        (
            "session-capabilities",
            schemars::schema_for!(SessionCapabilitiesMessage),
            "session:capabilities",
            "session:capabilities envelope (S2C)",
        ),
        (
            "session-clock",
            schemars::schema_for!(SessionClockMessage),
            "session:clock",
            "session:clock envelope (S2C)",
        ),
        (
            "presence-batch",
            schemars::schema_for!(PresenceBatchMessage),
            "presence:batch",
            "presence:batch envelope (S2C)",
        ),
        (
            "room-error",
            schemars::schema_for!(RoomErrorMessage),
            "room:error",
            "room:error envelope (S2C)",
        ),
        (
            "playlist-preview-result",
            schemars::schema_for!(PreviewResultMessage),
            "playlist:preview:result",
            "playlist:preview:result envelope (S2C)",
        ),
        (
            "playlist-import-result",
            schemars::schema_for!(ImportResultMessage),
            "playlist:import:result",
            "playlist:import:result envelope (S2C)",
        ),
        (
            "local-media-read",
            schemars::schema_for!(LocalMediaReadMessage),
            "local-media:read",
            "local-media:read envelope (S2C)",
        ),
        (
            "local-media-ready-s2c",
            schemars::schema_for!(LocalMediaReadyReplyMessage),
            "local-media:ready",
            "local-media:ready reply (S2C)",
        ),
        (
            "local-media-webrtc-signal-s2c",
            schemars::schema_for!(LocalMediaSignalReceiveMessage),
            "local-media:webrtc:signal",
            "local-media:webrtc:signal echo (S2C)",
        ),
    ];
    for (stem, schema, fixed_type, title) in cases {
        let mut value = serde_json::to_value(&schema).expect("schema to JSON");
        assert!(
            value.get("description").is_some(),
            "missing doc-comment description for {stem}"
        );
        value["title"] = serde_json::Value::String(title.to_owned());
        // Pin the envelope discriminator: the message name is fixed per file.
        if let Some(props) = value.get_mut("properties").and_then(|p| p.get_mut("type")) {
            props["const"] = serde_json::Value::String(fixed_type.to_owned());
            props
                .as_object_mut()
                .expect("type prop is an object")
                .remove("type");
        }
        let path = dir.join(format!("{stem}.json"));
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&value).expect("pretty") + "\n",
        )
        .expect("write schema");
        println!("wrote {}", path.display());
    }
}
