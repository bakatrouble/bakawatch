//! Room-deletion key-sweep tests over the in-process [`KevyStore`].
//!
//! Moved out of the `bakasync-ws` crate (SYNC-207 step 6): the fake lives
//! in the monolith test support, so the script-behaviour tests run here
//! against the real `KevyStore` instead of a second fake.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

mod support;

use support::kevy_store::KevyStore;

use bakasync_ws::realtime::admission::{Caller, SiteRole};
use bakasync_ws::realtime::delete::{
    DeleteError, DeleteOutcome, confirm_matches, delete_audit_entry, delete_room,
};
use bakasync_ws::realtime::state::{OwnerKind, RoomState, create_room_state};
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

use bakasync_store::valkey::keys;
use bakasync_ws::realtime::playlist_preview::{PreviewRecord, PreviewStore, save_preview};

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
        delete_room(&store, &store, "r1", &owner()).await,
        Ok(DeleteOutcome::Deleted)
    );

    assert!(!store.has_key(&keys::room_state("r1")));
    assert!(!store.has_key(&keys::playlist_preview("p-r1")));
    assert_eq!(
        store.set_members(&keys::playlist_room_previews("r1")),
        [] as [std::string::String; 0]
    );
    assert!(!store.has_key(&keys::local_media("m-r1")));
    assert!(!store.has_key(&keys::local_media_blocks("m-r1")));
    assert!(!store.has_key(&keys::local_media_block("m-r1", 0)));
    assert!(!store.has_key(&keys::local_media_room_owner("r1", "owner-1")));
    assert_eq!(
        store.set_members(&keys::local_media_room_ids("r1")),
        [] as [std::string::String; 0]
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
        delete_room(&store, &store, "r9", &owner()).await,
        Ok(DeleteOutcome::Deleted)
    );
    assert!(!store.has_key(&keys::playlist_preview("p-9")));
    assert_eq!(
        store.set_members(&keys::playlist_room_previews("r9")),
        [] as [std::string::String; 0]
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
        delete_room(&store, &store, "r1", &owner()).await,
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
        delete_room(&store, &store, "a1", &admin).await,
        Ok(DeleteOutcome::Deleted)
    );

    assert!(!indexed(&store, "a1"));
    assert!(indexed(&store, "u1"));
    assert!(owner_indexed(&store, "owner-1", "u1"));
    assert!(!store.has_key(&keys::user_rooms("anon-1")));
}
