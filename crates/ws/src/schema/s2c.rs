//! Flat S2C room events: snapshot, control, presence.
//!
//! Thin re-export of [`bakasync_schema::snapshot`].
//! Snapshot/control/presence ride the room fan-out (ticker and mutation
//! paths); rejection and errors answer the sender's socket only.

pub use bakasync_schema::snapshot::{
    PlaybackPosition, PresenceBatchBody, PresenceBatchMessage, PresenceEntry, RoomControlMessage,
    RoomControlPayload, RoomPlaybackPayload, RoomSnapshotMessage, RoomSnapshotPayload,
    RoomStateView, RoomStructurePayload, snapshot_payload,
};
