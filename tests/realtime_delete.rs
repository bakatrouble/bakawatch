//! Room-deletion key-sweep tests over the in-process [`SqlStore`],
//! against the real store instead of a second fake.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use bakasync_domain::caller::{Caller, SiteRole};
use bakasync_domain::state::{OwnerKind, RoomState, create_room_state};
use bakasync_realtime::delete::{
    DeleteError, DeleteOutcome, confirm_matches, delete_audit_entry, delete_room,
};
#[tokio::test]
async fn confirm_is_exact_slug_match() {
    let state = create_room_state("my-room", "u1", OwnerKind::User, 1);
    assert!(confirm_matches(&state, "my-room"));
    assert!(!confirm_matches(&state, "my-room "));
    assert!(!confirm_matches(&state, "MY-ROOM"));
    assert!(!confirm_matches(&state, ""));
}

#[tokio::test]
async fn error_codes_cover_http_and_ws() {
    assert_eq!(DeleteError::NotFound.code(), "room_not_found");
    assert_eq!(DeleteError::Forbidden.code(), "unauthorized");
    assert_eq!(DeleteError::Store("x".to_owned()).code(), "internal");
}

#[tokio::test]
async fn audit_entry_shape_matches_admin_list() {
    let entry: serde_json::Value =
        serde_json::from_str(&delete_audit_entry("admin-1", "my-room", 7)).expect("json");
    assert_eq!(entry["actor"], "admin-1");
    assert_eq!(entry["action"], "room.delete");
    assert_eq!(entry["target"], "my-room");
    assert_eq!(entry["time"], 7);
}

use bakasync_realtime::playlist_preview::{PreviewRecord, PreviewStore, save_preview};
use bakasync_store::test_helpers::Kv;
use bakasync_store::test_helpers::{live_sql, live_valkey};
use bakasync_store::valkey::keys;

/// Persist a room like the claim path does: state JSON, `room:index`,
/// and the owner's `user:{uid}:rooms` entry for user-owned rooms.
async fn put_room(kv: &Kv, state: &RoomState) {
    kv.set(
        &keys::room_state(&state.room_id),
        &serde_json::to_string(state).expect("state serializes"),
    )
    .await;
    kv.sadd(keys::room_index(), &state.room_id).await;
    if state.owner_kind == OwnerKind::User {
        kv.sadd(&keys::user_rooms(&state.owner_id), &state.room_id)
            .await;
    }
}

/// Store local media like the media write path does: the meta JSON
/// (with `ownerUserId` for the sweep), the owner's set member, the
/// room-index member, `starts` block entries plus the block index.
async fn put_local_media(
    kv: &Kv,
    room_id: &str,
    owner_id: &str,
    media_id: &str,
    block_starts: &[u64],
) {
    kv.set(
        &keys::local_media(media_id),
        &format!(r#"{{"id":{media_id:?},"roomId":{room_id:?},"ownerUserId":{owner_id:?}}}"#),
    )
    .await;
    kv.sadd(&keys::local_media_room_owner(room_id, owner_id), media_id)
        .await;
    kv.sadd(&keys::local_media_room_ids(room_id), media_id)
        .await;
    for start in block_starts {
        kv.set(&keys::local_media_block(media_id, *start), "Zg==")
            .await;
        kv.sadd(&keys::local_media_blocks(media_id), &start.to_string())
            .await;
    }
}

/// Whether the id is still in `room:index`.
async fn indexed(kv: &Kv, room_id: &str) -> bool {
    indexed_in(kv, keys::room_index(), room_id).await
}

/// Whether `room_id` is still in the owner's `user:{uid}:rooms` set.
async fn owner_indexed(kv: &Kv, uid: &str, room_id: &str) -> bool {
    indexed_in(kv, &keys::user_rooms(uid), room_id).await
}

async fn indexed_in(kv: &Kv, set_key: &str, room_id: &str) -> bool {
    kv.set_members(set_key).await.contains(&room_id.to_owned())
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
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    for room in ["r1", "r2"] {
        put_room(
            &valkey.kv,
            &create_room_state(room, "owner-1", OwnerKind::User, 1),
        )
        .await;
        save_preview(&valkey.store, &preview(room, &format!("p-{room}")))
            .await
            .expect("save preview");
        put_local_media(
            &valkey.kv,
            room,
            "owner-1",
            &format!("m-{room}"),
            &[0, 262_144],
        )
        .await;
    }

    assert_eq!(
        delete_room(&valkey.store, &store, "r1", &owner()).await,
        Ok(DeleteOutcome::Deleted)
    );

    assert!(!valkey.kv.has_key(&keys::room_state("r1")).await);
    assert!(!valkey.kv.has_key(&keys::playlist_preview("p-r1")).await);
    assert_eq!(
        valkey
            .kv
            .set_members(&keys::playlist_room_previews("r1"))
            .await,
        [] as [std::string::String; 0]
    );
    assert!(!valkey.kv.has_key(&keys::local_media("m-r1")).await);
    assert!(!valkey.kv.has_key(&keys::local_media_blocks("m-r1")).await);
    assert!(!valkey.kv.has_key(&keys::local_media_block("m-r1", 0)).await);
    assert!(
        !valkey
            .kv
            .has_key(&keys::local_media_room_owner("r1", "owner-1"))
            .await
    );
    assert_eq!(
        valkey
            .kv
            .set_members(&keys::local_media_room_ids("r1"))
            .await,
        [] as [std::string::String; 0]
    );
    assert!(!indexed(&valkey.kv, "r1").await);

    // The other room is untouched: state, preview, media, blocks, indexes.
    assert!(valkey.kv.has_key(&keys::room_state("r2")).await);
    assert!(valkey.kv.has_key(&keys::playlist_preview("p-r2")).await);
    assert_eq!(
        valkey
            .kv
            .set_members(&keys::playlist_room_previews("r2"))
            .await,
        vec!["p-r2".to_owned()]
    );
    assert!(valkey.kv.has_key(&keys::local_media("m-r2")).await);
    assert!(valkey.kv.has_key(&keys::local_media_blocks("m-r2")).await);
    assert!(valkey.kv.has_key(&keys::local_media_block("m-r2", 0)).await);
    assert!(
        valkey
            .kv
            .has_key(&keys::local_media_room_owner("r2", "owner-1"))
            .await
    );
    assert_eq!(
        valkey
            .kv
            .set_members(&keys::local_media_room_ids("r2"))
            .await,
        vec!["m-r2".to_owned()]
    );
    assert!(indexed(&valkey.kv, "r2").await);
}

#[tokio::test]
async fn preview_saved_then_deleted_leaves_no_index_member() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    put_room(
        &valkey.kv,
        &create_room_state("r9", "owner-1", OwnerKind::User, 1),
    )
    .await;
    let record = preview("r9", "p-9");
    save_preview(&valkey.store, &record)
        .await
        .expect("save preview");
    assert_eq!(
        valkey
            .kv
            .set_members(&keys::playlist_room_previews("r9"))
            .await,
        vec!["p-9".to_owned()]
    );
    assert_eq!(
        valkey
            .store
            .get_preview(&keys::playlist_preview("p-9"))
            .await
            .expect("read preview"),
        Some(serde_json::to_string(&record).expect("record json"))
    );

    assert_eq!(
        delete_room(&valkey.store, &store, "r9", &owner()).await,
        Ok(DeleteOutcome::Deleted)
    );
    assert!(!valkey.kv.has_key(&keys::playlist_preview("p-9")).await);
    assert_eq!(
        valkey
            .kv
            .set_members(&keys::playlist_room_previews("r9"))
            .await,
        [] as [std::string::String; 0]
    );
}

#[tokio::test]
async fn delete_user_room_clears_only_its_owner_member() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    put_room(
        &valkey.kv,
        &create_room_state("r1", "owner-1", OwnerKind::User, 1),
    )
    .await;
    put_room(
        &valkey.kv,
        &create_room_state("r2", "owner-1", OwnerKind::User, 1),
    )
    .await;
    put_room(
        &valkey.kv,
        &create_room_state("r3", "owner-2", OwnerKind::User, 1),
    )
    .await;

    assert_eq!(
        delete_room(&valkey.store, &store, "r1", &owner()).await,
        Ok(DeleteOutcome::Deleted)
    );

    assert!(!indexed(&valkey.kv, "r1").await);
    assert!(indexed(&valkey.kv, "r2").await);
    assert!(indexed(&valkey.kv, "r3").await);
    assert!(!owner_indexed(&valkey.kv, "owner-1", "r1").await);
    assert!(owner_indexed(&valkey.kv, "owner-1", "r2").await);
    assert!(owner_indexed(&valkey.kv, "owner-2", "r3").await);
}

#[tokio::test]
async fn delete_anonymous_room_touches_no_owner_index() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    put_room(
        &valkey.kv,
        &create_room_state("a1", "anon-1", OwnerKind::Anonymous, 1),
    )
    .await;
    put_room(
        &valkey.kv,
        &create_room_state("u1", "owner-1", OwnerKind::User, 1),
    )
    .await;
    let admin = Caller::Account {
        user_id: "admin-1".to_owned(),
        site_role: SiteRole::Admin,
    };

    assert_eq!(
        delete_room(&valkey.store, &store, "a1", &admin).await,
        Ok(DeleteOutcome::Deleted)
    );

    assert!(!indexed(&valkey.kv, "a1").await);
    assert!(indexed(&valkey.kv, "u1").await);
    assert!(owner_indexed(&valkey.kv, "owner-1", "u1").await);
    assert!(!valkey.kv.has_key(&keys::user_rooms("anon-1")).await);
}
