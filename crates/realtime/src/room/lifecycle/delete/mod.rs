//! Room deletion.
//!
//! [`delete_room`] removes every key family of a room: the state JSON (which
//! carries the playlist and action log), the identity hashes, the presence
//! hash, the local-media meta and block cache plus the per-user owner sets
//! (swept via the `media:local:room:{room}:ids` index), and the playlist
//! preview entries bound to the room (swept via the
//! `playlist:room:{room}:previews` index, one Lua script per sweep so no
//! partial state remains and no keyspace SCAN is needed), and the room's
//! local-media viewer capabilities (swept via the `viewer:{room}:members`
//! index). It then removes the id
//! from `room:index` (which frees the slug), from the owner's
//! `user:{uid}:rooms` entry for user-owned rooms (anonymous owners were
//! never indexed), from `room:pending-prunes`, and from the SQL registry
//! ([`RoomsRepo::remove_room`](bakawatch_store::repos::RoomsRepo::remove_room)).
//! Proxy tokens need no sweep: the media proxy checks the room state key
//! through [`LiveRoomsRepo`](bakawatch_store::repos::LiveRoomsRepo), so a
//! deleted room rejects its tokens. The caller must be the owner (session
//! account, or the anonymous `userId + userSecret` pair, T06) or a site
//! admin; an admin deleting someone else's room writes one entry through
//! [`AuditRepo::append_audit`](bakawatch_store::repos::AuditRepo::append_audit)
//! (SQL in production).
pub mod request;

use std::fmt::Debug;

use crate::identity::stored_identity_matches;
use bakawatch_schema::audit::AuditAction;
use bakawatch_schema::room::caller::{Caller, SiteRole};
use bakawatch_schema::room::{OwnerKind, RoomState};
use bakawatch_store::Store;
use bakawatch_store::repos::audit::AuditEntry;
use bakawatch_store::valkey::keys;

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

/// `true` when the `confirm` body equals the room slug (which is the room
/// id). Shared by the HTTP and WS paths.
#[must_use]
pub fn confirm_matches(state: &RoomState, confirm: &str) -> bool {
    state.room_id == confirm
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

/// One audit entry for an admin deleting someone else's room.
#[must_use]
pub fn delete_audit_entry(actor: &str, room_id: &str, now_secs: u64) -> AuditEntry {
    AuditEntry {
        actor: actor.to_owned(),
        action: AuditAction::RoomDelete,
        target: room_id.to_owned(),
        time_secs: i64::try_from(now_secs).unwrap_or(i64::MAX),
    }
}

/// Whether `actor` owns `state`: id match, plus the secret check for
/// anonymous owners (T06). Store failures map to [`DeleteError::Store`].
pub async fn check_owner(
    store: &Store,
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
        } => {
            let hash = store
                .live
                .identity_hash(&state.room_id, user_id)
                .await
                .map_err(|err| DeleteError::Store(format!("{err:?}")))?;
            Ok(stored_identity_matches(hash.as_deref(), user_secret))
        }
    }
}

/// Delete `room_id` when `actor` is the owner or a site admin. Removes every
/// room key family (media and previews via their per-room index sets), frees
/// the slug via `room:index`, removes the SQL registry row, and audits an
/// admin deleting someone else's room through [`AuditRepo`] (SQL in
/// production, so the admin audit readers see it).
pub async fn delete_room(
    store: &Store,
    room_id: &str,
    actor: &Caller,
) -> Result<DeleteOutcome, DeleteError> {
    let state = store
        .live
        .get_state(room_id)
        .await
        .map_err(|err| DeleteError::Store(format!("{err:?}")))?
        .ok_or(DeleteError::NotFound)?;
    let owner = check_owner(store, &state, actor).await?;
    let admin = is_site_admin(actor);
    if !owner && !admin {
        return Err(DeleteError::Forbidden);
    }
    remove_room_data(store, room_id, &state).await?;
    // The SQL registry mirrors the Valkey index; absent rows are ignored.
    store
        .rooms
        .remove_room(room_id)
        .await
        .map_err(|err| DeleteError::Store(format!("{err:?}")))?;
    if admin && actor.user_id() != state.owner_id {
        let entry = delete_audit_entry(actor.user_id(), room_id, now_secs());
        store
            .audit
            .append_audit(&entry)
            .await
            .map_err(|err| DeleteError::Store(format!("{err:?}")))?;
    }
    tracing::info!(
        room = %bakawatch_telemetry::redact::redact("roomId", room_id),
        actor = %bakawatch_telemetry::redact::redact("userId", actor.user_id()),
        admin = admin,
        "room deleted"
    );
    Ok(DeleteOutcome::Deleted)
}

/// Remove every key family of `room_id` plus its index entries without any
/// ownership check: the state JSON, the
/// identity and presence hashes, the local-media meta/block/owner sets,
/// playlist previews and local-media viewer capabilities (swept via their
/// per-room index sets, never SCAN), the
/// `room:index` member, the owner's `user:{uid}:rooms` member for user-owned
/// rooms, and the `room:pending-prunes` member. The caller loads the state
/// first (the owner kind decides the owner-set removal) and audits when its
/// own path requires it.
pub async fn remove_room_data(
    store: &Store,
    room_id: &str,
    state: &RoomState,
) -> Result<(), DeleteError> {
    let store_err = |err: &dyn Debug| DeleteError::Store(format!("{err:?}"));
    let mut garbage = vec![
        keys::room_state(room_id),
        keys::room_identity(room_id),
        keys::room_presence(room_id),
    ];
    garbage.extend(
        state
            .playlist
            .iter()
            .map(|item| keys::room_resolved(room_id, &item.id)),
    );
    for id in store
        .live
        .take_room_media(room_id)
        .await
        .map_err(|err| store_err(&err))?
    {
        garbage.push(keys::local_media(&id));
        garbage.push(keys::local_media_blocks(&id));
    }
    for id in store
        .live
        .take_room_previews(room_id)
        .await
        .map_err(|err| store_err(&err))?
    {
        garbage.push(keys::playlist_preview(&id));
    }
    store
        .live
        .delete_keys(&garbage)
        .await
        .map_err(|err| store_err(&err))?;
    store
        .media
        .viewer_delete_room(room_id)
        .await
        .map_err(|err| store_err(&err))?;
    // The state was loaded by the caller, so the owner uid is still known
    // even though the state key is already gone. Anonymous owners were never
    // indexed (`None` skips the owner set).
    let owner_uid = if state.owner_kind == OwnerKind::User {
        Some(state.owner_id.as_str())
    } else {
        None
    };
    store
        .live
        .remove_from_index(room_id, owner_uid)
        .await
        .map_err(|err| store_err(&err))?;
    store
        .live
        .remove_from_pending(room_id)
        .await
        .map_err(|err| store_err(&err))?;
    Ok(())
}

/// Current Unix time in seconds, for audit entries. Local copy of the
/// `bakawatch_store::cli_admin::now_secs` helper, so the crate never imports
/// the CLI layer; second resolution matches the A06 entries.
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
