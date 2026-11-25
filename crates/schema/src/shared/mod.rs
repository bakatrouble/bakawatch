//! Shared payloads: value types the WebSocket and HTTP layers both use, plus
//! the in-process fan-out channel. Each module stays a single vocabulary.

pub mod fanout;
pub mod media;
pub mod playback;
pub mod playlist;
pub mod room;

pub use fanout::FanoutEvent;
pub use media::AbrVariant;
pub use playback::PlaybackMode;
pub use playback::command::{
    PlaybackCommand, PlaybackError, PlaybackLoopVideoMessage, PlaybackOp, PlaybackPauseMessage,
    PlaybackPlayMessage, PlaybackRateMessage, PlaybackSeekMessage, SponsorCancelMessage,
    SponsorUndoMessage,
};
pub use playlist::command::{
    AdvanceReason, PlaylistAdvanceMessage, PlaylistCommand, PlaylistItemDurationMessage,
    PlaylistItemErrorMessage, PlaylistItemTitleMessage, PlaylistSelectMessage,
};
pub use playlist::import::{
    AddedItemView, EntryIssueView, ImportOutcome, PreviewEntryView, PreviewResultMessage,
};
pub use room::join::{RoomDeleteMessage, RoomJoinMessage, SessionKind};
pub use room::notices::admission::{
    AdmissionChangedMessage, AdmissionChangedPayload, RoomJoinRejectedMessage,
    RoomJoinRejectedPayload,
};
pub use room::notices::error::{RoomErrorMessage, RoomErrorPayload};
pub use room::notices::lifecycle::{
    RoomDeletedMessage, RoomDeletedPayload, RoomKickedMessage, RoomKickedPayload,
    RoomRenamedMessage, RoomRenamedPayload,
};
pub use room::notices::session::{
    SessionCapabilitiesMessage, SessionCapabilitiesPayload, SessionClockMessage,
    SessionClockPayload,
};
pub use room::presence::{
    CursorPointMessage, ParticipantUpdateMessage, SeekPreviewMessage, ViewerMediaPreferencesMessage,
};
pub use room::snapshot::{
    PlaybackPosition, PresenceBatchBody, PresenceBatchMessage, PresenceEntry, RoomControlMessage,
    RoomControlPayload, RoomPlaybackPayload, RoomSnapshotMessage, RoomSnapshotPayload,
    RoomStateView, RoomStructurePayload,
};
