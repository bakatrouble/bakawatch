//! Durable room registry: the `room:{id}:state` records and the
//! `room:index` / `user:{uid}:rooms` index sets behind [`RoomRegistry`].
//!
//! The Valkey implementation owns its room helpers here: the slug claim
//! ([`slugs`](bakasync_domain::slugs) normalization plus
//! [`Store::claim_room_slug`](crate::valkey::Store::claim_room_slug)),
//! the key builders, and the index listings in
//! [`AdminBackend`](crate::admin::AdminBackend). The sweep lookup reads
//! the room index and state; the SQL backend serves it from a query.

use bakasync_domain::state::{OwnerKind, RoomState};

/// Inputs for one [`RoomRegistry::register_room`] call: the room's slug,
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

/// Outcome of [`RoomRegistry::rename_room`]: the moved record, or why the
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

/// Live room-state reads for list views: the canonical Valkey
/// record behind the durable registry row. The registry `state_json` goes
/// stale after creation (mutations persist to Valkey only), so listings
/// that need fresh playlist/presence data read through here and fall back
/// to the registry record when the live state is gone.
pub trait LiveRoomState: Sync {
    /// Backend error; failures fall back to the registry record, never fail
    /// the listing.
    type Error: std::fmt::Debug + Send;

    /// The live room record, or `None` when the room is unknown (or the
    /// backend has no live half).
    fn live_room_state(
        &self,
        slug: &str,
    ) -> impl std::future::Future<Output = Result<Option<RoomState>, Self::Error>> + Send;
}
/// Durable room index: register a room, find it by slug, list the rooms
/// owned by a user, rename a room to a new slug, remove a room, and list
/// the sweep candidates whose empty age passed a cutoff. Valkey types never
/// appear in the signatures.
pub trait RoomRegistry: Sync {
    /// Backend error; any error fails the request (no silent fallback).
    /// `Send` because handlers hold the error across awaits, and handler
    /// futures must be `Send`.
    type Error: std::fmt::Debug + Send;

    /// Atomically claim `slug` and persist its record; `None` when the slug
    /// is taken (or invalid), so concurrent claims have exactly one winner.
    fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> impl std::future::Future<Output = Result<Option<RoomState>, Self::Error>> + Send;

    /// The persisted room record, or `None` when the room is unknown.
    fn find_room(
        &self,
        slug: &str,
    ) -> impl std::future::Future<Output = Result<Option<RoomState>, Self::Error>> + Send;

    /// Room states owned by `uid` (`ownerKind == user`), in no particular
    /// order. Stale index members are skipped, never an error.
    fn list_owned_rooms(
        &self,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RoomState>, Self::Error>> + Send;

    /// Remove a room: drop the state plus its `room:index` and owner-index
    /// entries. Absent rooms are ignored.
    fn remove_room(
        &self,
        room_id: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;

    /// Move a room to a new slug: the record keeps its
    /// owner and history, gains the new `room_id` and `permanent: true`,
    /// and the source slug stops resolving. Slugs normalize like the
    /// room-creation path (case-insensitive); an invalid new slug reports
    /// `Taken`, an invalid or unknown source slug `NotFound` — either way
    /// nothing moves. The handler validates first and tells `slug_invalid`
    /// apart from `slug_taken` itself.
    fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> impl std::future::Future<Output = Result<RenameOutcome, Self::Error>> + Send;

    /// Rooms whose empty age passed `empty_older_than_ms`
    /// (`empty_since_ms <= cutoff`), in no particular order. Backed by the
    /// existing room index and state for now; permanence and liveness are
    /// judged by the caller, as in the sweeper.
    fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> impl std::future::Future<Output = Result<Vec<RoomState>, Self::Error>> + Send;
}
