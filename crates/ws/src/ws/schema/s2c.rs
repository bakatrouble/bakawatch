//! Flat S2C room events: snapshot, control, presence.
//!
//! Thin re-export of [`bakasync_domain::snapshot`] (SYNC-204 step 3).
//! Snapshot/control/presence ride the room fan-out (ticker and mutation
//! paths); rejection and errors answer the sender's socket only.

pub use bakasync_domain::snapshot::{
    PlaybackPosition, PresenceBatchBody, PresenceBatchMessage, PresenceEntry, RoomControlMessage,
    RoomControlPayload, RoomPlaybackPayload, RoomSnapshotMessage, RoomSnapshotPayload,
    RoomStateView, RoomStructurePayload, snapshot_payload,
};
