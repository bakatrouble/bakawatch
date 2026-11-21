//! Durable room registry: the `room:{id}:state` records and the
//! `room:index` / `user:{uid}:rooms` index sets behind [`RoomRegistry`].
//!
//! The Valkey implementation owns its room helpers here (SYNC-203 step 2):
//! the slug claim ([`slugs`](bakasync_domain::slugs) normalization plus
//! [`Store::claim_room_slug`](crate::valkey::Store::claim_room_slug)), the
//! [`keys`]), and the index listings in
//! [`AdminBackend`](crate::admin::AdminBackend). The sweep
//! lookup is backed by the existing room index and state for now (a SQL
//! backend will serve it from a query later). No behaviour change from the
//! previous `realtime::*` helpers: same scripts, same mappings.

use crate::admin::AdminBackend;
use crate::valkey::{Store, keys};

/// Room rename script, defined once in [`valkey::scripts`](crate::valkey::scripts)
/// with every other Lua script; re-exported here so existing paths keep working.
pub use crate::valkey::scripts::RENAME_ROOM_SCRIPT;
use bakasync_domain::slugs::normalize_custom_slug;
use bakasync_domain::state::{OwnerKind, RoomState, create_room_state, state_publish_payload};

fn corrupt_store_error() -> crate::valkey::StoreError {
    crate::valkey::StoreError::client_msg("corrupt room state")
}

/// Read `room:{id}:state`; `None` when unknown. Present-but-corrupt records
/// surface the same `corrupt room state` store error as before.
async fn read_room_state(
    store: &Store,
    room_id: &str,
) -> Result<Option<RoomState>, crate::valkey::StoreError> {
    let raw: Option<String> = store.get(&keys::room_state(room_id)).await?;
    match raw {
        None => Ok(None),
        Some(json) => match serde_json::from_str::<RoomState>(&json) {
            Ok(state) => Ok(Some(state)),
            Err(_) => Err(corrupt_store_error()),
        },
    }
}

/// Normalize `raw` and atomically claim it, storing `state_json`.
/// The first claim wins; losers get `false`.
async fn claim_custom_slug(
    store: &Store,
    raw: &str,
    state_json: &str,
) -> Result<String, ClaimFailed> {
    let slug = normalize_custom_slug(raw).map_err(|_| ClaimFailed::Invalid)?;
    if store
        .claim_room_slug(&slug, state_json)
        .await
        .map_err(ClaimFailed::Store)?
    {
        Ok(slug)
    } else {
        Err(ClaimFailed::Taken)
    }
}

enum ClaimFailed {
    Invalid,
    Taken,
    Store(crate::valkey::StoreError),
}

/// Remove the id from `room:index` and, when `owner` is a user, from that
/// owner's `user:{uid}:rooms` set.
async fn remove_from_index(
    store: &Store,
    room_id: &str,
    owner: Option<&str>,
) -> Result<(), crate::valkey::StoreError> {
    store.remove_room_from_index(room_id, owner).await
}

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

/// Outcome of [`RoomRegistry::rename_room`]: the moved record, or why the
/// room did not move. `Taken` and `NotFound` change nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum RenameOutcome {
    /// The room now lives under the new slug (record carries the new
    /// `room_id` and `permanent: true`). Boxed: the record dwarfs the
    /// refusal variants.
    Renamed(Box<RoomState>),
    /// The new slug is already claimed; the old room is untouched.
    Taken,
    /// No room lives under the old slug; nothing was created.
    NotFound,
}

/// Live room-state reads for list views (SYNC-167): the canonical Valkey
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

    /// Move a room to a new slug (SYNC-161 upgrade): the record keeps its
    /// owner and history, gains the new `room_id` and `permanent: true`,
    /// and the old slug stops resolving. Slugs normalize like the
    /// room-creation path (case-insensitive); an invalid new slug reports
    /// `Taken`, an invalid or unknown old slug `NotFound` — either way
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

impl RoomRegistry for Store {
    type Error = crate::valkey::StoreError;

    async fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, Self::Error> {
        // Normalize exactly like the room-creation path: the stored record,
        // the state key, and the index all use the normalized slug.
        let slug = match normalize_custom_slug(reg.slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(None),
        };
        let mut fresh = create_room_state(&slug, reg.owner_id, reg.owner_kind, reg.now_ms);
        fresh.permanent = reg.permanent;
        fresh.display_name = reg.display_name.map(str::to_owned);
        let json = serde_json::to_string(&fresh).map_err(|err| {
            crate::valkey::StoreError::client_detail("room state", err.to_string())
        })?;
        match claim_custom_slug(self, &slug, &json).await {
            Ok(slug) => match read_room_state(self, &slug).await {
                Ok(state) => Ok(state.or(Some(fresh))),
                Err(err) => Err(err),
            },
            Err(ClaimFailed::Taken | ClaimFailed::Invalid) => Ok(None),
            Err(ClaimFailed::Store(err)) => Err(err),
        }
    }

    async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        read_room_state(self, slug).await
    }

    async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        AdminBackend::list_owned_room_states(self, uid).await
    }

    async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
        // Same index sets the delete flow frees, plus the state record.
        // Full deletion (presence, previews, media) stays in `delete`.
        let owner = match read_room_state(self, room_id).await? {
            Some(state) if state.owner_kind == OwnerKind::User => Some(state.owner_id),
            _ => None,
        };
        remove_from_index(self, room_id, owner.as_deref()).await?;
        self.del(&keys::room_state(room_id)).await
    }

    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<RenameOutcome, Self::Error> {
        // Normalize exactly like the room-creation path; the handler already
        // validated, so an invalid new slug reads back as taken (taken and
        // invalid both refuse the move) and an invalid old slug misses.
        let old_slug = match normalize_custom_slug(old_slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(RenameOutcome::NotFound),
        };
        let new_slug = match normalize_custom_slug(new_slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(RenameOutcome::Taken),
        };
        // Same-slug sets are a no-op (the settings form is pre-filled).
        let old_state = match read_room_state(self, &old_slug).await? {
            Some(state) => state,
            None => return Ok(RenameOutcome::NotFound),
        };
        if old_slug == new_slug {
            return Ok(RenameOutcome::Renamed(old_state.into()));
        }
        // The moved record keeps its owner and history, gains the new id
        // and permanence, and bumps the revision so caches pick it up.
        let mut fresh = old_state;
        fresh.room_id = new_slug.to_owned();
        fresh.permanent = true;
        fresh.updated_at = now_ms;
        fresh.revision = fresh.revision.saturating_add(1);
        let json = serde_json::to_string(&fresh).map_err(|err| {
            crate::valkey::StoreError::client_detail("room state", err.to_string())
        })?;
        let owner_key =
            (fresh.owner_kind == OwnerKind::User).then(|| keys::user_rooms(&fresh.owner_id));
        let owner_set = owner_key.as_deref().unwrap_or("");
        let moved: i64 = self
            .eval(
                RENAME_ROOM_SCRIPT,
                &[
                    keys::room_state(&old_slug).as_str(),
                    keys::room_state(&new_slug).as_str(),
                    keys::room_index(),
                    owner_set,
                    keys::room_identity(&old_slug).as_str(),
                    keys::room_identity(&new_slug).as_str(),
                    keys::room_presence(&old_slug).as_str(),
                    keys::room_presence(&new_slug).as_str(),
                    keys::room_pending_prunes(),
                    keys::playlist_room_previews(&old_slug).as_str(),
                    keys::playlist_room_previews(&new_slug).as_str(),
                    keys::local_media_room_ids(&old_slug).as_str(),
                    keys::local_media_room_ids(&new_slug).as_str(),
                    keys::viewer_room_members(&old_slug).as_str(),
                    keys::viewer_room_members(&new_slug).as_str(),
                ],
                &[old_slug.as_str(), new_slug.as_str(), json.as_str()],
            )
            .await?;
        match moved {
            1 => {
                // Publish on the new channel so the ticker/cache pick the
                // moved record up; best-effort, like `put_room_state`.
                let _ = self
                    .publish(&keys::room_state(&new_slug), &state_publish_payload(&fresh))
                    .await;
                Ok(RenameOutcome::Renamed(fresh.into()))
            }
            0 => Ok(RenameOutcome::Taken),
            _ => Ok(RenameOutcome::NotFound),
        }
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
    type Error = crate::valkey::StoreError;

    async fn live_room_state(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        read_room_state(self, slug).await
    }
}
