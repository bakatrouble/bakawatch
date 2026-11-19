//! Durable room registry: the `room:{id}:state` records and the
//! `room:index` / `user:{uid}:rooms` index sets behind [`RoomRegistry`].
//!
//! The Valkey implementation wraps the existing room helpers: the slug
//! claim in [`slugs`](crate::realtime::slugs), the room-state reads in
//! [`store`](crate::realtime::store), and the index listings in
//! [`AdminBackend`](crate::routes::admin_store::AdminBackend). The sweep
//! lookup is backed by the existing room index and state for now (a SQL
//! backend will serve it from a query later). No Lua script is moved or
//! rewritten here.

use crate::realtime::delete_store::DeleteStore;
use crate::realtime::slugs::{self, SlugError};
use crate::realtime::state::{OwnerKind, RoomState, create_room_state};
use crate::realtime::store::RoomStoreError;
use crate::routes::admin_store::AdminBackend;
use crate::store::{Store, keys};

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
    /// Optional display name (SYNC-150); `None` falls back to the slug.
    pub display_name: Option<&'a str>,
    /// Creation time in unix millis.
    pub now_ms: i64,
}

/// Durable room index: register a room, find it by slug, list the rooms
/// owned by a user, remove a room, and list the sweep candidates whose
/// empty age passed a cutoff. Valkey types never appear in the signatures.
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
    ///
    /// Slug upgrade (SYNC-161) will add a `rename_room` operation next to
    /// this one; it is deliberately absent here (no importer, no migration
    /// in SYNC-164).
    fn remove_room(
        &self,
        room_id: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;

    /// Rooms whose empty age passed `empty_older_than_ms`
    /// (`empty_since_ms <= cutoff`), in no particular order. Backed by the
    /// existing room index and state for now; permanence and liveness are
    /// judged by the caller, as in the sweeper.
    fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> impl std::future::Future<Output = Result<Vec<RoomState>, Self::Error>> + Send;
}

impl RoomRegistry for Store {
    type Error = crate::store::StoreError;

    async fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, Self::Error> {
        // Normalize exactly like the room-creation path: the stored record,
        // the state key, and the index all use the normalized slug.
        let slug = match slugs::normalize_custom_slug(reg.slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(None),
        };
        let mut fresh = create_room_state(&slug, reg.owner_id, reg.owner_kind, reg.now_ms);
        fresh.permanent = reg.permanent;
        fresh.display_name = reg.display_name.map(str::to_owned);
        let json = serde_json::to_string(&fresh).map_err(|err| {
            crate::store::StoreError::from(redis::RedisError::from((
                redis::ErrorKind::Client,
                "room state",
                err.to_string(),
            )))
        })?;
        match slugs::claim_custom_slug(self, &slug, &json).await {
            Ok(slug) => match self.get_room_state(&slug).await {
                Ok(state) => Ok(state.or(Some(fresh))),
                Err(RoomStoreError::Store(err)) => Err(err),
                Err(RoomStoreError::Json(_)) => Err(crate::store::StoreError::from(
                    redis::RedisError::from((redis::ErrorKind::Client, "corrupt room state")),
                )),
            },
            Err(SlugError::Taken | SlugError::Invalid | SlugError::RetriesExhausted) => Ok(None),
            Err(SlugError::Store(err)) => Err(err),
        }
    }

    async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        match self.get_room_state(slug).await {
            Ok(state) => Ok(state),
            Err(RoomStoreError::Store(err)) => Err(err),
            Err(RoomStoreError::Json(_)) => Err(crate::store::StoreError::from(
                redis::RedisError::from((redis::ErrorKind::Client, "corrupt room state")),
            )),
        }
    }

    async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        AdminBackend::list_owned_room_states(self, uid).await
    }

    async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
        // Same index sets the delete flow frees, plus the state record.
        // Full deletion (presence, previews, media) stays in `delete`.
        let owner = match DeleteStore::load_state(self, room_id).await? {
            Some(state) if state.owner_kind == OwnerKind::User => Some(state.owner_id),
            _ => None,
        };
        DeleteStore::remove_from_index(self, room_id, owner.as_deref()).await?;
        self.del(&keys::room_state(room_id)).await
    }

    async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<RoomState>, Self::Error> {
        Ok(AdminBackend::list_room_states(self)
            .await?
            .into_iter()
            .filter(|state| {
                state
                    .empty_since_ms
                    .is_some_and(|since| since <= empty_older_than_ms)
            })
            .collect())
    }
}
