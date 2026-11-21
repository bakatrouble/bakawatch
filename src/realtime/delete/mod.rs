//! Room deletion (`PLAN.md` §2.10, T25).
//!
//! [`delete_room`] removes every key family of a room: the state JSON (which
//! carries the playlist and action log), the identity hashes, the presence
//! hash, the local-media meta and block cache plus the per-user owner sets
//! (swept via the `media:local:room:{room}:ids` index), and the playlist
//! preview entries bound to the room (swept via the
//! `playlist:room:{room}:previews` index, one Lua script per sweep so no
//! partial state remains and no keyspace SCAN is needed). It then removes the id
//! from `room:index`, from `room:pending-prunes`, and from the SQL registry
//! ([`RoomRegistry::remove_room`](crate::storage::RoomRegistry)). Proxy
//! tokens need no sweep: [`crate::media::proxy::handler::RoomExists`]
//! reads the state key, so a deleted room rejects its tokens. The caller must
//! be the owner (session account, or the anonymous `userId + userSecret`
//! pair, T06) or a site admin; an admin deleting someone else's room writes
//! one entry through the [`AuditLog`](crate::storage::AuditLog) trait (SQL
//! in production). The Valkey seam lives in [`super::delete_store`].

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/kevy_store.rs"]
mod kevy_store;
use std::fmt::Debug;

use serde_json::json;

use super::admission::{Caller, SiteRole};
use super::delete_store::DeleteStore;
use super::state::RoomState;
use crate::storage::valkey::keys;
use crate::storage::{AuditLog, RoomRegistry};

/// Outcome of [`delete_room`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteOutcome {
    /// The room existed and every key family was removed.
    Deleted,
}

/// Why [`delete_room`] refused or failed.
#[derive(Debug, PartialEq, Eq)]
pub enum DeleteError {
    /// No room state for the id (HTTP 404, WS `room_not_found`).
    NotFound,
    /// The caller is neither the owner nor a site admin (HTTP 403, WS
    /// `unauthorized`).
    Forbidden,
    /// The store failed (HTTP 500, WS `internal`); fail-closed.
    Store(String),
}

impl DeleteError {
    /// Wire/JSON code for the failure.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound => "room_not_found",
            Self::Forbidden => "unauthorized",
            Self::Store(_) => "internal",
        }
    }
}

/// `true` when the `confirm` body equals the room slug (SYNC-186: the
/// public slug, not the internal id). Shared by the HTTP and WS paths.
#[must_use]
pub fn confirm_matches(slug: &str, confirm: &str) -> bool {
    slug == confirm
}

/// `true` for a site-admin account caller (never anonymous).
#[must_use]
pub fn is_site_admin(actor: &Caller) -> bool {
    matches!(
        actor,
        Caller::Account {
            site_role: SiteRole::Admin,
            ..
        }
    )
}

/// One `audit:admin` JSON entry for an admin deleting someone else's room.
/// Same shape as the A06 entries (`actor`/`action`/`target`/`time`).
#[must_use]
pub fn delete_audit_entry(actor: &str, room_id: &str, now_secs: u64) -> String {
    json!({
        "actor": actor,
        "action": "room.delete",
        "target": room_id,
        "time": now_secs,
    })
    .to_string()
}

/// Whether `actor` owns `state`: id match, plus the secret check for
/// anonymous owners (T06). Store failures map to [`DeleteError::Store`].
pub async fn check_owner<S: DeleteStore>(
    store: &S,
    state: &RoomState,
    actor: &Caller,
) -> Result<bool, DeleteError> {
    if actor.user_id() != state.owner_id {
        return Ok(false);
    }
    match actor {
        Caller::Account { .. } => Ok(true),
        Caller::Anonymous {
            user_id,
            user_secret,
        } => store
            .identity_matches(&state.id, user_id, user_secret)
            .await
            .map_err(|err| DeleteError::Store(format!("{err:?}"))),
    }
}

/// Delete `slug` (public) when `actor` is the owner or a site admin.
/// Resolves the slug to its internal id through the registry (SQL), removes
/// every Valkey key family by id, then removes the SQL row. Audits an admin
/// deleting someone else's room through [`AuditLog`] (SQL in production).
pub async fn delete_room<S: DeleteStore, M: RoomRegistry + AuditLog>(
    store: &S,
    meta: &M,
    slug: &str,
    actor: &Caller,
) -> Result<DeleteOutcome, DeleteError> {
    // SYNC-186: resolve the slug via the registry (SQL); fall back to the
    // Valkey store for test backends that seed only it (there id == slug).
    let state = match RoomRegistry::find_room(meta, slug)
        .await
        .map_err(|err| DeleteError::Store(format!("{err:?}")))?
    {
        Some(state) => state,
        None => store
            .load_state(slug)
            .await
            .map_err(|err| DeleteError::Store(format!("{err:?}")))?
            .ok_or(DeleteError::NotFound)?,
    };
    let id = state.id.clone();
    let owner = check_owner(store, &state, actor).await?;
    let admin = is_site_admin(actor);
    if !owner && !admin {
        return Err(DeleteError::Forbidden);
    }
    remove_room_data(store, &id, &state)
        .await
        .map_err(|err| DeleteError::Store(store_error(&err)))?;
    // Valkey first, then the SQL row (SYNC-186); absent rows are ignored.
    RoomRegistry::remove_room(meta, &id)
        .await
        .map_err(|err| DeleteError::Store(format!("{err:?}")))?;
    if admin && actor.user_id() != state.owner_id {
        let entry = delete_audit_entry(actor.user_id(), slug, crate::cli::admin::now_secs());
        AuditLog::append_audit(meta, &entry)
            .await
            .map_err(|err| DeleteError::Store(format!("{err:?}")))?;
    }
    tracing::info!(
        room = %crate::telemetry::redact("roomId", slug),
        actor = %crate::telemetry::redact("userId", actor.user_id()),
        admin = admin,
        "room deleted"
    );
    Ok(DeleteOutcome::Deleted)
}

/// Remove every key family of `room_id` plus its index entries without any
/// ownership check (SYNC-160 temporary-room sweeper): the state JSON, the
/// identity and presence hashes, the local-media meta/block/owner sets and
/// playlist previews (swept via their per-room index sets, never SCAN), the
/// `room:index` member, and the `room:pending-prunes` member (SYNC-186: no
/// owner index; owner lists live in SQL).
pub async fn remove_room_data<S: DeleteStore>(
    store: &S,
    room_id: &str,
    _state: &RoomState,
) -> Result<(), S::Error> {
    let mut garbage = vec![
        keys::room_state(room_id),
        keys::room_identity(room_id),
        keys::room_presence(room_id),
    ];
    for id in store.take_room_media(room_id).await? {
        garbage.push(keys::local_media(&id));
        garbage.push(keys::local_media_blocks(&id));
    }
    for id in store.take_room_previews(room_id).await? {
        garbage.push(keys::playlist_preview(&id));
    }
    store.delete_keys(&garbage).await?;
    store.remove_from_index(room_id).await?;
    store.remove_from_pending(room_id).await?;
    Ok(())
}

fn store_error(err: &impl Debug) -> String {
    format!("{err:?}")
}

#[cfg(test)]
mod tests;
