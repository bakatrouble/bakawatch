//! Storage seams the realtime engine programs against. The traits live here
//! and are implemented by the repo structs in [`crate::store`]; realtime
//! holds the logic that calls them.

use std::fmt::{Debug, Display};

use bakasync_domain::state::RoomState;

/// Store seam for room deletion: the batched key sweeps and index removals
/// behind one trait. Backend errors fail the request (never silent).
pub trait DeleteStore: Sync {
    /// Backend error.
    type Error: Debug + Send;
    /// The persisted room record, or `None` when the room is unknown.
    fn load_state(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<Option<RoomState>, Self::Error>> + Send;
    /// The stored identity hash for `(room, user)`, or `None` when absent.
    /// Verification is the caller's job.
    fn identity_hash(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send;
    /// Atomically sweep one room's playlist previews and return the swept
    /// preview ids.
    fn take_room_previews(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<Vec<String>, Self::Error>> + Send;
    /// Atomically sweep one room's local media and return the swept media
    /// ids.
    fn take_room_media(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<Vec<String>, Self::Error>> + Send;
    /// Delete keys; absent keys are ignored.
    fn delete_keys(
        &self,
        room_keys: &[String],
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Remove the room from the index (frees the slug) and, for a user owner,
    /// from that owner's room set. `None` skips the owner set.
    fn remove_from_index(
        &self,
        room_id: &str,
        owner: Option<&str>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Remove the room from the pending-prunes set.
    fn remove_from_pending(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// Store seam for the playlist REST pipeline: the stored identity hash and
/// the room record the pipeline authorizes against.
pub trait PlaylistAuthStore: Sync {
    /// Backend error.
    type Error: Debug + Send;
    /// The persisted room record, or `None` when the room is unknown.
    fn load_state(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<Option<RoomState>, Self::Error>> + Send;
    /// The stored identity hash for `(room, user)`, or `None` when absent.
    fn identity_hash(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send;
}

/// Store seam for `PATCH /api/rooms/{id}/settings`: persist one mutated
/// room record.
pub trait SaveRoomState: Sync {
    /// Backend error.
    type Error: Debug + Send;
    /// Persist the record; the repo writes only the half that changed.
    fn save_room_state(
        &self,
        state: &RoomState,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// Room-state seam behind the playlist re-queue handler.
pub trait ReclaimRoomStore {
    /// Load or save failure (logged; the pass counts it as a marked error).
    type Error: Display;
    /// Load the room state, or `None` when the room is gone.
    fn load_room(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<Option<RoomState>, Self::Error>> + Send;
    /// Persist the room state.
    fn save_room(&self, state: &RoomState) -> impl Future<Output = Result<(), Self::Error>> + Send;
}
