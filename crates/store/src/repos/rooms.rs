//! Durable room registry rows: register a room, find or list it, rename
//! it, remove it, and list sweeper candidates.
//!
//! The SQL registry ([`SqlStore`](crate::sql::SqlStore)) is the only
//! implementation. A row holds the durable half of the record plus the
//! extracted columns the owner listing and sweep filter need; reads merge
//! the live half from the `room:{id}:state` Valkey key. The slug claim and
//! the key families a rename relocates sit in [`crate::store`].

use bakawatch_schema::room::{OwnerKind, RoomState};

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
