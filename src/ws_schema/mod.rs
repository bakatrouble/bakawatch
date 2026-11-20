//! Flat WebSocket message schemas for the AsyncAPI document (`PLAN.md` §2.3).
//!
//! The wire envelope is flat: `{type, requestId?, sourceUserId?, …fields
//! inline}`. Every struct here models one message exactly that way — the
//! discriminator `type`, the optional envelope meta (`requestId`,
//! `sourceUserId`), and the message fields side by side. There is no nested
//! envelope `payload` object; S2C events that carry a nested `payload` key
//! model it as an ordinary message field (a `serde_json::Value`).
//!
//! These types are never used at runtime. They are documentation for the
//! AsyncAPI document: `cargo run --example export_asyncapi` reads the doc
//! comments (`@openapi`, `@channel`) and writes `docs/asyncapi/asyncapi.yaml`.
//! Doc comments become schema descriptions, and each message's `type` is
//! pinned to its wire name with a `const`.

pub mod c2s_media;
pub mod c2s_playback;
pub mod c2s_playlist;
pub mod c2s_room;
pub mod s2c;
pub mod s2c_media;

mod channels;

pub use c2s_media::{
    AbrPublishMessage, LocalMediaChunkMessage, LocalMediaReadyMessage, LocalMediaSignalMessage,
    ParticipantUpdateMessage, SeekPreviewMessage, ViewerMediaPreferencesMessage,
    ViewerRemintMessage, WebrtcSignalLegacyMessage,
};
pub use c2s_playback::{
    PlaybackLoopPlaylistMessage, PlaybackLoopVideoMessage, PlaybackPauseMessage,
    PlaybackPlayMessage, PlaybackRateMessage, PlaybackSeekMessage,
};
pub use c2s_playlist::{
    PlaylistAddLocalMessage, PlaylistAddUrlMessage, PlaylistAdvanceMessage, PlaylistImportMessage,
    PlaylistItemDurationMessage, PlaylistItemErrorMessage, PlaylistItemTitleMessage,
    PlaylistPreviewMessage, PlaylistRemoveMessage, PlaylistRenameMessage, PlaylistReorderMessage,
    PlaylistRetryMessage, PlaylistSelectMessage,
};
pub use c2s_room::{
    ParticipantRoleUpdateMessage, RoomDefaultRoleSetMessage, RoomDeleteMessage,
    RoomDisplayNameSetMessage, RoomJoinMessage, RoomPasswordClearMessage, RoomPasswordSetMessage,
    RoomSlugSetMessage, RoomYoutubeIframeSetMessage,
};
pub use s2c::{
    AdmissionChangedMessage, PresenceBatchMessage, RoomControlMessage, RoomDeletedMessage,
    RoomErrorMessage, RoomJoinRejectedMessage, RoomSnapshotMessage, RoomStateMessage,
    SessionCapabilitiesMessage, SessionClockMessage,
};
pub use s2c_media::{
    ImportResultMessage, LocalMediaReadMessage, LocalMediaReadyReplyMessage,
    LocalMediaSignalReceiveMessage, PreviewResultMessage,
};
