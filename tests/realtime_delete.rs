//! Room-deletion key-sweep tests over the real store (live Valkey plus
//! in-memory SQLite), instead of a second fake.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use bakawatch_realtime::room::lifecycle::delete::{
    DeleteError, DeleteOutcome, confirm_matches, delete_audit_entry, delete_room,
};
use bakawatch_schema::room::caller::{Caller, SiteRole};
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, RoomState};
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

use bakawatch_realtime::playlist::preview::{PreviewRecord, save_preview};
use bakawatch_store::media::model::LocalMediaMeta;
use bakawatch_store::media::seams::{BlockCache, MediaMetaStore};
use bakawatch_store::test_helpers::{Kv, live_sql, live_valkey};
use bakawatch_store::valkey::keys;
use bakawatch_store::{RoomRegistration, RoomRegistry, Store};

/// A store on a fresh keyspace, plus the raw handle on the same keyspace for
/// the index sets no repo reads (owner sets, room media and preview indexes).
async fn fixture() -> (Store, Kv) {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    (Store::from_parts(valkey.store, sql), valkey.kv)
}

/// Persist a room like the production join path does: the live record and
/// index through the slug claim, plus the SQL registry row ownership and
/// deletion read.
async fn put_room(store: &Store, state: &RoomState) {
    store
        .live
        .release_slug(&state.room_id)
        .await
        .expect("release previous record");
    let json = serde_json::to_string(state).expect("state serializes");
    let claimed = store
        .live
        .claim_slug(&state.room_id, &json)
        .await
        .expect("claim slug");
    assert!(claimed, "slug is free for the fixture room");
    store
        .rooms
        .register_room(RoomRegistration {
            slug: &state.room_id,
            owner_id: &state.owner_id,
            owner_kind: state.owner_kind,
            permanent: state.permanent,
            display_name: state.display_name.as_deref(),
            now_ms: state.owner_updated_at,
        })
        .await
        .expect("register room");
}

/// Whether `room_id` is in the SQL owner list for `uid` (the canonical
/// owner membership; the legacy Valkey owner set is write-only).
async fn owner_listed(store: &Store, uid: &str, room_id: &str) -> bool {
    use bakawatch_store::RoomRegistry as _;
    store
        .rooms
        .list_owned_rooms(uid)
        .await
        .expect("list owned rooms")
        .iter()
        .any(|room| room.room_id == room_id)
}

/// Store local media like the media write path does: the meta record (which
/// indexes the room's media ids), the owner's set member, and one block per
/// start offset (which indexes the media's blocks).
async fn put_local_media(
    store: &Store,
    room_id: &str,
    owner_id: &str,
    media_id: &str,
    block_starts: &[u64],
) {
    let meta = LocalMediaMeta {
        id: media_id.to_owned(),
        room_id: room_id.to_owned(),
        owner_user_id: owner_id.to_owned(),
        name: String::new(),
        size_bytes: None,
        content_type: None,
        ready: false,
        abr: None,
    };
    store.media.meta_put(&meta).await.expect("meta put");
    store
        .media
        .owner_add(room_id, owner_id, media_id)
        .await
        .expect("owner add");
    for start in block_starts {
        store
            .media
            .block_put(media_id, *start, b"f")
            .await
            .expect("block put");
    }
}

/// Whether the live room record exists.
async fn has_state(store: &Store, room_id: &str) -> bool {
    store
        .live
        .get_state(room_id)
        .await
        .expect("read room state")
        .is_some()
}

/// Whether the playlist preview record exists.
async fn has_preview(store: &Store, preview_key: &str) -> bool {
    store
        .live
        .preview_get(preview_key)
        .await
        .expect("read preview")
        .is_some()
}

/// Whether the local media meta record exists.
async fn has_meta(store: &Store, media_id: &str) -> bool {
    store
        .media
        .meta_get(media_id)
        .await
        .expect("read media meta")
        .is_some()
}

/// Whether the media block at `start` exists.
async fn has_block(store: &Store, media_id: &str, start: u64) -> bool {
    store
        .media
        .block_get(media_id, start)
        .await
        .expect("read media block")
        .is_some()
}

/// Whether the id is still in `room:index`.
async fn indexed(store: &Store, room_id: &str) -> bool {
    store
        .live
        .slug_indexed(room_id)
        .await
        .expect("read room index")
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
    let (store, kv) = fixture().await;
    for room in ["r1", "r2"] {
        put_room(
            &store,
            &create_room_state(room, "owner-1", OwnerKind::User, 1),
        )
        .await;
        save_preview(&store.live, &preview(room, &format!("p-{room}")))
            .await
            .expect("save preview");
        put_local_media(&store, room, "owner-1", &format!("m-{room}"), &[0, 262_144]).await;
    }

    assert_eq!(
        delete_room(&store.live, &store.rooms, &store.audit, "r1", &owner()).await,
        Ok(DeleteOutcome::Deleted)
    );

    assert!(!has_state(&store, "r1").await);
    assert!(!has_preview(&store, &keys::playlist_preview("p-r1")).await);
    assert_eq!(
        kv.set_members(&keys::playlist_room_previews("r1")).await,
        [] as [std::string::String; 0]
    );
    assert!(!has_meta(&store, "m-r1").await);
    assert!(!kv.has_key(&keys::local_media_blocks("m-r1")).await);
    assert!(!has_block(&store, "m-r1", 0).await);
    assert!(
        !kv.has_key(&keys::local_media_room_owner("r1", "owner-1"))
            .await
    );
    assert_eq!(
        kv.set_members(&keys::local_media_room_ids("r1")).await,
        [] as [std::string::String; 0]
    );
    assert!(!indexed(&store, "r1").await);

    // The other room is untouched: state, preview, media, blocks, indexes.
    assert!(has_state(&store, "r2").await);
    assert!(has_preview(&store, &keys::playlist_preview("p-r2")).await);
    assert_eq!(
        kv.set_members(&keys::playlist_room_previews("r2")).await,
        vec!["p-r2".to_owned()]
    );
    assert!(has_meta(&store, "m-r2").await);
    assert!(kv.has_key(&keys::local_media_blocks("m-r2")).await);
    assert!(has_block(&store, "m-r2", 0).await);
    assert!(
        kv.has_key(&keys::local_media_room_owner("r2", "owner-1"))
            .await
    );
    assert_eq!(
        kv.set_members(&keys::local_media_room_ids("r2")).await,
        vec!["m-r2".to_owned()]
    );
    assert!(indexed(&store, "r2").await);
}

#[tokio::test]
async fn preview_saved_then_deleted_leaves_no_index_member() {
    let (store, kv) = fixture().await;
    put_room(
        &store,
        &create_room_state("r9", "owner-1", OwnerKind::User, 1),
    )
    .await;
    let record = preview("r9", "p-9");
    save_preview(&store.live, &record)
        .await
        .expect("save preview");
    assert_eq!(
        kv.set_members(&keys::playlist_room_previews("r9")).await,
        vec!["p-9".to_owned()]
    );
    assert_eq!(
        store
            .live
            .preview_get(&keys::playlist_preview("p-9"))
            .await
            .expect("read preview"),
        Some(serde_json::to_string(&record).expect("record json"))
    );

    assert_eq!(
        delete_room(&store.live, &store.rooms, &store.audit, "r9", &owner()).await,
        Ok(DeleteOutcome::Deleted)
    );
    assert!(!has_preview(&store, &keys::playlist_preview("p-9")).await);
    assert_eq!(
        kv.set_members(&keys::playlist_room_previews("r9")).await,
        [] as [std::string::String; 0]
    );
}

#[tokio::test]
async fn delete_user_room_clears_only_its_owner_member() {
    let (store, _kv) = fixture().await;
    put_room(
        &store,
        &create_room_state("r1", "owner-1", OwnerKind::User, 1),
    )
    .await;
    put_room(
        &store,
        &create_room_state("r2", "owner-1", OwnerKind::User, 1),
    )
    .await;
    put_room(
        &store,
        &create_room_state("r3", "owner-2", OwnerKind::User, 1),
    )
    .await;

    assert_eq!(
        delete_room(&store.live, &store.rooms, &store.audit, "r1", &owner()).await,
        Ok(DeleteOutcome::Deleted)
    );

    assert!(!indexed(&store, "r1").await);
    assert!(indexed(&store, "r2").await);
    assert!(indexed(&store, "r3").await);
    assert!(!owner_listed(&store, "owner-1", "r1").await);
    assert!(owner_listed(&store, "owner-1", "r2").await);
    assert!(owner_listed(&store, "owner-2", "r3").await);
}

#[tokio::test]
async fn delete_anonymous_room_touches_no_owner_index() {
    let (store, kv) = fixture().await;
    put_room(
        &store,
        &create_room_state("a1", "anon-1", OwnerKind::Anonymous, 1),
    )
    .await;
    put_room(
        &store,
        &create_room_state("u1", "owner-1", OwnerKind::User, 1),
    )
    .await;
    let admin = Caller::Account {
        user_id: "admin-1".to_owned(),
        site_role: SiteRole::Admin,
    };

    assert_eq!(
        delete_room(&store.live, &store.rooms, &store.audit, "a1", &admin).await,
        Ok(DeleteOutcome::Deleted)
    );

    assert!(!indexed(&store, "a1").await);
    assert!(indexed(&store, "u1").await);
    assert!(owner_listed(&store, "owner-1", "u1").await);
    assert!(!kv.has_key(&keys::user_rooms("anon-1")).await);
}
