//! Durable room registry rows: register a room, find or list it, rename
//! it, remove it, and list sweeper candidates.
//!
//! The SQL registry ([`SqlStore`](crate::sql::SqlStore)) is the only
//! implementation. A row holds the durable half of the record plus the
//! extracted columns the owner listing and sweep filter need; reads merge
//! the live half from the `room:{id}:state` Valkey key. The slug claim and
//! the key families a rename relocates sit in [`crate::store`].

use bakawatch_schema::room::{OwnerKind, RoomState};

use crate::sql::{SqlStore, SqlStoreError};

/// Inputs for one room registration: the room's slug,
/// owner, permanence, and display name. `now_ms` stamps the fresh record
/// (owner/creation time and the initial empty age).
#[derive(Debug, Clone, Copy)]
pub struct RoomRegistration<'a> {
    /// Room slug (`room:{id}`); claimed atomically, first claim wins.
    pub slug: &'a str,
    /// Owner id (account uid for users, browser id for anonymous owners).
    pub owner_id: &'a str,
    /// Whether the owner is a logged-in account or anonymous.
    pub owner_kind: OwnerKind,
    /// Custom-slug rooms are permanent (never swept); random-slug rooms are
    /// temporary.
    pub permanent: bool,
    /// Optional display name; `None` falls back to the slug.
    pub display_name: Option<&'a str>,
    /// Creation time in unix millis.
    pub now_ms: i64,
}

/// Outcome of a room rename: the moved record, or why the
/// room did not move. `Taken` and `NotFound` change nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum RenameOutcome {
    /// The room now lives under the new slug (record carries the new
    /// `room_id` and `permanent: true`). Boxed: the record dwarfs the
    /// refusal variants.
    Renamed(Box<RoomState>),
    /// The new slug is already claimed; the source room is untouched.
    Taken,
    /// No room lives under the source slug; nothing was created.
    NotFound,
}

/// Durable room registry (SQL). The whole record with its live half is
/// [`LiveRoomsRepo`](crate::repos::LiveRoomsRepo).
#[derive(Clone, Debug)]
pub struct RoomsRepo {
    pub(crate) sql: SqlStore,
}

impl RoomsRepo {
    /// Register a room in the durable registry.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, SqlStoreError> {
        self.sql.register_room(reg).await
    }

    /// The durable room with this slug, merged with its live half.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, SqlStoreError> {
        self.sql.find_room(slug).await
    }

    /// Rooms owned by `uid`, merged with their live halves.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, SqlStoreError> {
        self.sql.list_owned_rooms(uid).await
    }

    /// Remove a room's registry row.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn remove_room(&self, room_id: &str) -> Result<(), SqlStoreError> {
        self.sql.remove_room(room_id).await
    }

    /// Rename a room's slug in the registry.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<RenameOutcome, SqlStoreError> {
        self.sql.rename_room(old_slug, new_slug, now_ms).await
    }

    /// Rooms empty for at least `empty_older_than_ms`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<RoomState>, SqlStoreError> {
        self.sql.sweep_candidates(empty_older_than_ms).await
    }

    /// The live room state for `slug`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn live_room_state(&self, slug: &str) -> Result<Option<RoomState>, SqlStoreError> {
        self.sql.live_room_state(slug).await
    }
}
