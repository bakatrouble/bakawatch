//! Room deletion (`PLAN.md` §2.10, T25).
//!
//! [`delete_room`] removes every key family of a room: the state JSON (which
//! carries the playlist and action log), the identity hashes, the presence
//! hash, the local-media meta and block cache plus the per-user owner sets
//! (swept via the `media:local:room:{room}:ids` index), and the playlist
//! preview entries bound to the room (swept via the
//! `playlist:room:{room}:previews` index, one Lua script per sweep so no
//! partial state remains and no keyspace SCAN is needed). It then removes the id
//! from `room:index` (which frees the slug), from the owner's
//! `user:{uid}:rooms` entry for user-owned rooms (anonymous owners were
//! never indexed), and from `room:pending-prunes`.
//! Proxy tokens need no sweep: [`crate::media::proxy::handler::RoomExists`]
//! reads the state key, so a deleted room rejects its tokens. The caller must
//! be the owner (session account, or the anonymous `userId + userSecret`
//! pair, T06) or a site admin; an admin deleting someone else's room writes
//! one entry to `audit:admin` through the A06 writer. The store seam lives in
//! [`super::delete_store`].

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../tests/support/kevy_store.rs"]
mod kevy_store;
use std::fmt::Debug;

use serde_json::json;

use super::admission::{Caller, SiteRole};
use super::delete_store::DeleteStore;
use super::state::{OwnerKind, RoomState};
use crate::store::keys;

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
            .identity_matches(&state.room_id, user_id, user_secret)
            .await
            .map_err(|err| DeleteError::Store(format!("{err:?}"))),
    }
}

/// Delete `room_id` when `actor` is the owner or a site admin. Removes every
/// room key family (media and previews via their per-room index sets), frees
/// the slug via `room:index`, and audits an admin deleting someone else's
/// room.
pub async fn delete_room<S: DeleteStore>(
    store: &S,
    room_id: &str,
    actor: &Caller,
) -> Result<DeleteOutcome, DeleteError> {
    let state = store
        .load_state(room_id)
        .await
        .map_err(|err| DeleteError::Store(format!("{err:?}")))?
        .ok_or(DeleteError::NotFound)?;
    let owner = check_owner(store, &state, actor).await?;
    let admin = is_site_admin(actor);
    if !owner && !admin {
        return Err(DeleteError::Forbidden);
    }
    let mut garbage = vec![
        keys::room_state(room_id),
        keys::room_identity(room_id),
        keys::room_presence(room_id),
    ];
    for id in store
        .take_room_media(room_id)
        .await
        .map_err(|err| DeleteError::Store(store_error(&err)))?
    {
        garbage.push(keys::local_media(&id));
        garbage.push(keys::local_media_blocks(&id));
    }
    for id in store
        .take_room_previews(room_id)
        .await
        .map_err(|err| DeleteError::Store(store_error(&err)))?
    {
        garbage.push(keys::playlist_preview(&id));
    }
    store
        .delete_keys(&garbage)
        .await
        .map_err(|err| DeleteError::Store(store_error(&err)))?;
    // The state was loaded above for the ownership check, so the owner uid
    // is still known here even though the state key is already gone.
    // Anonymous owners were never indexed (`None` skips the owner set).
    let owner_uid = if state.owner_kind == OwnerKind::User {
        Some(state.owner_id.as_str())
    } else {
        None
    };
    store
        .remove_from_index(room_id, owner_uid)
        .await
        .map_err(|err| DeleteError::Store(store_error(&err)))?;
    store
        .remove_from_pending(room_id)
        .await
        .map_err(|err| DeleteError::Store(store_error(&err)))?;
    if admin && actor.user_id() != state.owner_id {
        let entry = delete_audit_entry(actor.user_id(), room_id, crate::cli::admin::now_secs());
        store
            .append_audit(&entry)
            .await
            .map_err(|err| DeleteError::Store(store_error(&err)))?;
    }
    tracing::info!(
        room = %crate::telemetry::redact("roomId", room_id),
        actor = %crate::telemetry::redact("userId", actor.user_id()),
        admin = admin,
        "room deleted"
    );
    Ok(DeleteOutcome::Deleted)
}

fn store_error(err: &impl Debug) -> String {
    format!("{err:?}")
}

#[cfg(test)]
mod tests {
    use super::super::state::{OwnerKind, create_room_state};
    use super::*;

    use super::kevy_store::KevyStore;
    #[test]
    fn confirm_is_exact_slug_match() {
        let state = create_room_state("my-room", "u1", OwnerKind::User, 1);
        assert!(confirm_matches(&state, "my-room"));
        assert!(!confirm_matches(&state, "my-room "));
        assert!(!confirm_matches(&state, "MY-ROOM"));
        assert!(!confirm_matches(&state, ""));
    }

    #[test]
    fn error_codes_cover_http_and_ws() {
        assert_eq!(DeleteError::NotFound.code(), "room_not_found");
        assert_eq!(DeleteError::Forbidden.code(), "unauthorized");
        assert_eq!(DeleteError::Store("x".to_owned()).code(), "internal");
    }

    #[test]
    fn audit_entry_shape_matches_admin_list() {
        let entry: serde_json::Value =
            serde_json::from_str(&delete_audit_entry("admin-1", "my-room", 7)).expect("json");
        assert_eq!(entry["actor"], "admin-1");
        assert_eq!(entry["action"], "room.delete");
        assert_eq!(entry["target"], "my-room");
        assert_eq!(entry["time"], 7);
    }

    use super::super::playlist_preview::{PreviewRecord, PreviewStore, save_preview};

    /// Persist a room like the claim path does: state JSON, `room:index`,
    /// and the owner's `user:{uid}:rooms` entry for user-owned rooms.
    fn put_room(store: &KevyStore, state: &RoomState) {
        store.set(
            &keys::room_state(&state.room_id),
            &serde_json::to_string(state).expect("state serializes"),
        );
        store.sadd(keys::room_index(), &state.room_id);
        if state.owner_kind == OwnerKind::User {
            store.sadd(&keys::user_rooms(&state.owner_id), &state.room_id);
        }
    }

    /// Store local media like the media write path does: the meta JSON
    /// (with `ownerUserId` for the sweep), the owner's set member, the
    /// room-index member, `starts` block entries plus the block index.
    fn put_local_media(
        store: &KevyStore,
        room_id: &str,
        owner_id: &str,
        media_id: &str,
        block_starts: &[u64],
    ) {
        store.set(
            &keys::local_media(media_id),
            &format!(r#"{{"id":{media_id:?},"roomId":{room_id:?},"ownerUserId":{owner_id:?}}}"#),
        );
        store.sadd(&keys::local_media_room_owner(room_id, owner_id), media_id);
        store.sadd(&keys::local_media_room_ids(room_id), media_id);
        for start in block_starts {
            store.set(&keys::local_media_block(media_id, *start), "Zg==");
            store.sadd(&keys::local_media_blocks(media_id), &start.to_string());
        }
    }

    /// Whether the id is still in `room:index`.
    fn indexed(store: &KevyStore, room_id: &str) -> bool {
        indexed_in(store, keys::room_index(), room_id)
    }

    /// Whether `room_id` is still in the owner's `user:{uid}:rooms` set.
    fn owner_indexed(store: &KevyStore, uid: &str, room_id: &str) -> bool {
        indexed_in(store, &keys::user_rooms(uid), room_id)
    }

    fn indexed_in(store: &KevyStore, set_key: &str, room_id: &str) -> bool {
        store.set_members(set_key).contains(&room_id.to_owned())
    }

    fn owner() -> Caller {
        Caller::Account {
            user_id: "owner-1".to_owned(),
            site_role: SiteRole::User,
        }
    }

    fn preview(room: &str, id: &str) -> PreviewRecord {
        PreviewRecord {
            preview_id: id.to_owned(),
            room_id: room.to_owned(),
            caller_id: "owner-1".to_owned(),
            entries: vec![],
            truncated: false,
        }
    }

    #[tokio::test]
    async fn delete_removes_only_target_room_previews_and_media() {
        let store = KevyStore::default();
        for room in ["r1", "r2"] {
            put_room(
                &store,
                &create_room_state(room, "owner-1", OwnerKind::User, 1),
            );
            save_preview(&store, &preview(room, &format!("p-{room}")))
                .await
                .expect("save preview");
            put_local_media(&store, room, "owner-1", &format!("m-{room}"), &[0, 262_144]);
        }

        assert_eq!(
            delete_room(&store, "r1", &owner()).await,
            Ok(DeleteOutcome::Deleted)
        );

        assert!(!store.has_key(&keys::room_state("r1")));
        assert!(!store.has_key(&keys::playlist_preview("p-r1")));
        assert!(
            store
                .set_members(&keys::playlist_room_previews("r1"))
                .is_empty()
        );
        assert!(!store.has_key(&keys::local_media("m-r1")));
        assert!(!store.has_key(&keys::local_media_blocks("m-r1")));
        assert!(!store.has_key(&keys::local_media_block("m-r1", 0)));
        assert!(!store.has_key(&keys::local_media_room_owner("r1", "owner-1")));
        assert!(
            store
                .set_members(&keys::local_media_room_ids("r1"))
                .is_empty()
        );
        assert!(!indexed(&store, "r1"));

        // The other room is untouched: state, preview, media, blocks, indexes.
        assert!(store.has_key(&keys::room_state("r2")));
        assert!(store.has_key(&keys::playlist_preview("p-r2")));
        assert_eq!(
            store.set_members(&keys::playlist_room_previews("r2")),
            vec!["p-r2".to_owned()]
        );
        assert!(store.has_key(&keys::local_media("m-r2")));
        assert!(store.has_key(&keys::local_media_blocks("m-r2")));
        assert!(store.has_key(&keys::local_media_block("m-r2", 0)));
        assert!(store.has_key(&keys::local_media_room_owner("r2", "owner-1")));
        assert_eq!(
            store.set_members(&keys::local_media_room_ids("r2")),
            vec!["m-r2".to_owned()]
        );
        assert!(indexed(&store, "r2"));
    }

    #[tokio::test]
    async fn preview_saved_then_deleted_leaves_no_index_member() {
        let store = KevyStore::default();
        put_room(
            &store,
            &create_room_state("r9", "owner-1", OwnerKind::User, 1),
        );
        let record = preview("r9", "p-9");
        save_preview(&store, &record).await.expect("save preview");
        assert_eq!(
            store.set_members(&keys::playlist_room_previews("r9")),
            vec!["p-9".to_owned()]
        );
        assert_eq!(
            store
                .get_preview(&keys::playlist_preview("p-9"))
                .await
                .expect("read preview"),
            Some(serde_json::to_string(&record).expect("record json"))
        );

        assert_eq!(
            delete_room(&store, "r9", &owner()).await,
            Ok(DeleteOutcome::Deleted)
        );
        assert!(!store.has_key(&keys::playlist_preview("p-9")));
        assert!(
            store
                .set_members(&keys::playlist_room_previews("r9"))
                .is_empty()
        );
    }

    #[tokio::test]
    async fn delete_user_room_clears_only_its_owner_member() {
        let store = KevyStore::default();
        put_room(
            &store,
            &create_room_state("r1", "owner-1", OwnerKind::User, 1),
        );
        put_room(
            &store,
            &create_room_state("r2", "owner-1", OwnerKind::User, 1),
        );
        put_room(
            &store,
            &create_room_state("r3", "owner-2", OwnerKind::User, 1),
        );

        assert_eq!(
            delete_room(&store, "r1", &owner()).await,
            Ok(DeleteOutcome::Deleted)
        );

        assert!(!indexed(&store, "r1"));
        assert!(indexed(&store, "r2"));
        assert!(indexed(&store, "r3"));
        assert!(!owner_indexed(&store, "owner-1", "r1"));
        assert!(owner_indexed(&store, "owner-1", "r2"));
        assert!(owner_indexed(&store, "owner-2", "r3"));
    }

    #[tokio::test]
    async fn delete_anonymous_room_touches_no_owner_index() {
        let store = KevyStore::default();
        put_room(
            &store,
            &create_room_state("a1", "anon-1", OwnerKind::Anonymous, 1),
        );
        put_room(
            &store,
            &create_room_state("u1", "owner-1", OwnerKind::User, 1),
        );
        let admin = Caller::Account {
            user_id: "admin-1".to_owned(),
            site_role: SiteRole::Admin,
        };

        assert_eq!(
            delete_room(&store, "a1", &admin).await,
            Ok(DeleteOutcome::Deleted)
        );

        assert!(!indexed(&store, "a1"));
        assert!(indexed(&store, "u1"));
        assert!(owner_indexed(&store, "owner-1", "u1"));
        assert!(!store.has_key(&keys::user_rooms("anon-1")));
    }
}
