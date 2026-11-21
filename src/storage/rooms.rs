//! Durable room registry: the `room:{id}:state` records and the
//! `room:index` set behind [`RoomRegistry`].
//!
//! SYNC-186: rooms are identified internally by an immutable id. The slug is
//! a public handle stored in SQL (`slug` unique, `id` primary); Valkey holds
//! all live state keyed by the internal id. The persisted record holds no
//! slug (the in-memory `slug` field is `skip`ped); wire payloads keep the
//! slug as the public `roomId` and carry the internal `id` alongside it.
//!
//! The Valkey [`Store`] impl below is a compat shim where the slug doubles
//! as the id (live tests use the id as the slug); production uses
//! [`SqlStore`](crate::storage::sql::SqlStore), which joins the SQL
//! slug index to the Valkey live record.

use crate::realtime::slugs;
use crate::realtime::state::{RoomState, create_room_state, public_slug};
use crate::rest::admin_store::AdminBackend;
use crate::storage::valkey::{Store, keys};

/// Inputs for one [`RoomRegistry::register_room`] call.
#[derive(Debug, Clone, Copy)]
pub struct RoomRegistration<'a> {
    /// Public slug; claimed atomically, first claim wins.
    pub slug: &'a str,
    /// Owner id (account uid for users, browser id for anonymous owners).
    pub owner_id: &'a str,
    /// Whether the owner is a logged-in account or anonymous.
    pub owner_kind: crate::realtime::state::OwnerKind,
    /// Custom-slug rooms are permanent (never swept); random-slug rooms are
    /// temporary.
    pub permanent: bool,
    /// Optional display name (SYNC-150); `None` falls back to the slug.
    pub display_name: Option<&'a str>,
    /// Creation time in unix millis.
    pub now_ms: i64,
}

/// Outcome of [`RoomRegistry::rename_room`]: the slug moved, or why not.
/// `Taken` and `NotFound` change nothing. SYNC-186: rename is a single SQL
/// transaction on the row; Valkey keys are not moved and there is no
/// cross-store reconciliation to roll back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameOutcome {
    /// The SQL row now points at the new slug (same internal id).
    Renamed,
    /// The new slug is already claimed; the old room is untouched.
    Taken,
    /// No room lives under the old slug; nothing was created.
    NotFound,
}

/// Live room-state reads for list views (SYNC-167).
pub trait LiveRoomState: Sync {
    /// Backend error; failures fall back to the registry record, never fail
    /// the listing.
    type Error: std::fmt::Debug + Send;

    /// The live room record for `slug`, or `None` when unknown.
    fn live_room_state(
        &self,
        slug: &str,
    ) -> impl std::future::Future<Output = Result<Option<RoomState>, Self::Error>> + Send;
}

/// Durable room index: register a room, find it by slug, list the rooms
/// owned by a user, rename a room to a new slug, remove a room, and list
/// the sweep candidates whose empty age passed a cutoff.
pub trait RoomRegistry: Sync {
    /// Backend error; any error fails the request (no silent fallback).
    type Error: std::fmt::Debug + Send;

    /// Insert the SQL row (slug unique, first claim wins), then write the
    /// Valkey record under the new internal id. The row insert is the commit
    /// point; a failed Valkey write removes the row. `None` when the slug
    /// is taken (or invalid).
    fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> impl std::future::Future<Output = Result<Option<RoomState>, Self::Error>> + Send;

    /// One SQL lookup (slug to id), then Valkey by id. `None` when unknown.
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

    /// Remove Valkey keys by id, then the SQL row. Absent rooms are ignored.
    /// Takes the internal id (SYNC-186).
    fn remove_room(
        &self,
        id: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;

    /// One SQL transaction on the row; Valkey is not touched. Slugs normalize
    /// like the room-creation path; an invalid new slug reports `Taken`, an
    /// invalid or unknown old slug `NotFound`.
    fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> impl std::future::Future<Output = Result<RenameOutcome, Self::Error>> + Send;

    /// Candidates from Valkey live state whose empty age passed
    /// `empty_older_than_ms`, in no particular order.
    fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> impl std::future::Future<Output = Result<Vec<RoomState>, Self::Error>> + Send;
}

fn corrupt() -> crate::storage::valkey::StoreError {
    crate::storage::valkey::StoreError::from(redis::RedisError::from((
        redis::ErrorKind::Client,
        "corrupt room state",
    )))
}

fn with_slug(mut state: RoomState, slug: &str) -> RoomState {
    state.slug = slug.to_owned();
    state
}

impl RoomRegistry for Store {
    type Error = crate::storage::valkey::StoreError;

    async fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, Self::Error> {
        // Compat shim: the slug doubles as the internal id (live tests use
        // the id as the slug). Production uses SqlStore for real ids.
        let slug = match slugs::normalize_custom_slug(reg.slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(None),
        };
        if self
            .get_room_state(&slug)
            .await
            .map_err(|e| match e {
                crate::realtime::store::RoomStoreError::Store(err) => err,
                crate::realtime::store::RoomStoreError::Json(_) => corrupt(),
            })?
            .is_some()
        {
            return Ok(None);
        }
        let mut fresh = create_room_state(&slug, reg.owner_id, reg.owner_kind, reg.now_ms);
        fresh.slug = slug.clone();
        fresh.permanent = reg.permanent;
        fresh.display_name = reg.display_name.map(str::to_owned);
        let json = serde_json::to_string(&fresh).map_err(|err| {
            crate::storage::valkey::StoreError::from(redis::RedisError::from((
                redis::ErrorKind::Client,
                "room state",
                err.to_string(),
            )))
        })?;
        // First claim wins: SETNX, then index. No owner index (SYNC-186:
        // owner lists come from SQL; this shim lists via room:index).
        let claimed: i64 = self
            .eval(
                "return redis.call('SETNX', KEYS[1], ARGV[1])",
                &[keys::room_state(&slug).as_str()],
                &[json.as_str()],
            )
            .await?;
        if claimed != 1 {
            return Ok(None);
        }
        let _: i64 = self
            .eval(
                "redis.call('SADD', KEYS[1], ARGV[1]) return 1",
                &[keys::room_index()],
                &[slug.as_str()],
            )
            .await?;
        Ok(Some(fresh))
    }

    async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        let slug = match slugs::normalize_custom_slug(slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(None),
        };
        match self.get_room_state(&slug).await {
            Ok(Some(state)) => Ok(Some(with_slug(state, &slug))),
            Ok(None) => Ok(None),
            Err(crate::realtime::store::RoomStoreError::Store(err)) => Err(err),
            Err(crate::realtime::store::RoomStoreError::Json(_)) => Err(corrupt()),
        }
    }

    async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        // No owner index (SYNC-186): scan room:index and filter by owner.
        Ok(AdminBackend::list_room_states(self)
            .await?
            .into_iter()
            .filter(|s| {
                s.owner_kind == crate::realtime::state::OwnerKind::User && s.owner_id == uid
            })
            .map(|mut s| {
                let id = s.id.clone();
                if s.slug.is_empty() {
                    s.slug = id;
                }
                s
            })
            .collect())
    }

    async fn remove_room(&self, id: &str) -> Result<(), Self::Error> {
        self.del(&keys::room_state(id)).await?;
        let _: i64 = self
            .eval(
                "redis.call('SREM', KEYS[1], ARGV[1]) return 1",
                &[keys::room_index()],
                &[id],
            )
            .await?;
        Ok(())
    }

    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<RenameOutcome, Self::Error> {
        // Compat shim without Lua: move the state record only (other key
        // families stay behind; live rename tests are ignored). Production
        // rename is SQL-only and never calls this.
        let old_slug = match slugs::normalize_custom_slug(old_slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(RenameOutcome::NotFound),
        };
        let new_slug = match slugs::normalize_custom_slug(new_slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(RenameOutcome::Taken),
        };
        if old_slug == new_slug {
            return Ok(RenameOutcome::Renamed);
        }
        let old = match self.get_room_state(&old_slug).await {
            Ok(Some(state)) => state,
            Ok(None) => return Ok(RenameOutcome::NotFound),
            Err(crate::realtime::store::RoomStoreError::Store(err)) => return Err(err),
            Err(crate::realtime::store::RoomStoreError::Json(_)) => return Err(corrupt()),
        };
        if self
            .get_room_state(&new_slug)
            .await
            .map_err(|e| match e {
                crate::realtime::store::RoomStoreError::Store(err) => err,
                crate::realtime::store::RoomStoreError::Json(_) => corrupt(),
            })?
            .is_some()
        {
            return Ok(RenameOutcome::Taken);
        }
        let mut fresh = old;
        fresh.id = new_slug.clone();
        fresh.slug = new_slug.clone();
        fresh.permanent = true;
        fresh.updated_at = now_ms;
        fresh.revision = fresh.revision.saturating_add(1);
        let json = serde_json::to_string(&fresh).map_err(|err| {
            crate::storage::valkey::StoreError::from(redis::RedisError::from((
                redis::ErrorKind::Client,
                "room state",
                err.to_string(),
            )))
        })?;
        self.set(&keys::room_state(&new_slug), &json).await?;
        self.del(&keys::room_state(&old_slug)).await?;
        let _: i64 = self
            .eval(
                "redis.call('SREM', KEYS[1], ARGV[1]) redis.call('SADD', KEYS[1], ARGV[2]) return 1",
                &[keys::room_index()],
                &[old_slug.as_str(), new_slug.as_str()],
            )
            .await?;
        let _ = self
            .publish(
                &keys::room_state(&new_slug),
                &crate::realtime::store::state_publish_payload(&fresh),
            )
            .await;
        let _ = public_slug(&fresh);
        Ok(RenameOutcome::Renamed)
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

impl LiveRoomState for Store {
    type Error = crate::storage::valkey::StoreError;

    async fn live_room_state(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        match self.get_room_state(slug).await {
            Ok(Some(state)) => Ok(Some(with_slug(state, slug))),
            Ok(None) => Ok(None),
            Err(crate::realtime::store::RoomStoreError::Store(err)) => Err(err),
            Err(crate::realtime::store::RoomStoreError::Json(_)) => Err(corrupt()),
        }
    }
}
