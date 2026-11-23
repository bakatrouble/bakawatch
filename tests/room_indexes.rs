//! Index-backed listings and owner-index delete against the live Valkey and
//! an in-memory SQLite registry.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use bakawatch_realtime::room::lifecycle::delete::{DeleteOutcome, delete_room};
use bakawatch_schema::room::caller::{Caller, SiteRole};
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, RoomState};
use bakawatch_store::accounts::{RegisterOutcome, new_uid, register_account};
use bakawatch_store::admin::{AdminBackend, AdminRoomList};
use bakawatch_store::identities::{NewOidcAccount, OidcStore};
use bakawatch_store::test_helpers::{Kv, live_sql, live_valkey};
use bakawatch_store::valkey::keys;
use bakawatch_store::{RoomRegistration, RoomRegistry, Store};

/// Write a room's state and its Valkey index entries the way the claim path
/// does: state JSON, `room:index`, and the owner member for user-owned rooms.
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
}

/// Whether `room_id` is in the SQL owner list for `uid` (the canonical
/// owner membership).
async fn owner_listed(store: &Store, uid: &str, room_id: &str) -> bool {
    store
        .rooms
        .list_owned_rooms(uid)
        .await
        .expect("list owned rooms")
        .iter()
        .any(|room| room.room_id == room_id)
}

/// Register a room in the SQL registry (My Rooms and owner listings read it).
async fn register(store: &Store, state: &RoomState) {
    let _ = RoomRegistry::register_room(
        &store.rooms,
        RoomRegistration {
            slug: &state.room_id,
            owner_id: &state.owner_id,
            owner_kind: state.owner_kind,
            permanent: state.permanent,
            display_name: state.display_name.as_deref(),
            now_ms: state.owner_updated_at,
        },
    )
    .await
    .expect("register room");
}

/// The full store on a fresh keyspace, plus the raw handle on the same
/// keyspace for the sets no repo reads (owner sets, stale index members).
async fn stores() -> (Store, Kv) {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    (Store::from_parts(valkey.store, sql), valkey.kv)
}

#[tokio::test]
async fn account_list_comes_from_the_store() {
    let (store, _kv) = stores().await;
    for name in ["Zed", "amy"] {
        assert!(matches!(
            register_account(&store.accounts, name, "hash")
                .await
                .unwrap(),
            RegisterOutcome::Created { .. }
        ));
    }
    let uid = new_uid();
    store
        .identities
        .claim_oidc_account(NewOidcAccount {
            name_key: "user:name:moe",
            user_key: &format!("user:{uid}"),
            identities_key: &format!("user:{uid}:identities"),
            provider: "oidc",
            subject: "sub-1",
            uid: &uid,
            username: "Moe",
            created_at: "0",
        })
        .await
        .unwrap();
    let rows = store.admin.list_accounts().await.unwrap();
    let names: Vec<&str> = rows.iter().map(|row| row.username.as_str()).collect();
    assert_eq!(names, vec!["amy", "Moe", "Zed"]);
}

#[tokio::test]
async fn owned_rooms_come_from_the_registry() {
    let (store, _kv) = stores().await;
    let rooms = [
        create_room_state("r1", "u1", OwnerKind::User, 1000),
        create_room_state("r4", "u1", OwnerKind::User, 4000),
        create_room_state("r2", "u2", OwnerKind::User, 2000),
        create_room_state("r3", "u1", OwnerKind::Anonymous, 3000),
    ];
    for state in &rooms {
        put_room(&store, state).await;
        register(&store, state).await;
    }
    let mut mine: Vec<String> = RoomRegistry::list_owned_rooms(&store.rooms, "u1")
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    mine.sort();
    assert_eq!(
        mine,
        vec!["r1", "r4"],
        "anonymous rooms are not owner-listed"
    );
    let theirs: Vec<String> = RoomRegistry::list_owned_rooms(&store.rooms, "u2")
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    assert_eq!(theirs, vec!["r2"]);
    let none: Vec<String> = Vec::new();
    let nobody: Vec<String> = RoomRegistry::list_owned_rooms(&store.rooms, "nobody")
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    assert_eq!(nobody, none);
}

#[tokio::test]
async fn room_list_skips_index_entries_without_state() {
    let (store, kv) = stores().await;
    let state = create_room_state("r1", "u1", OwnerKind::User, 1000);
    put_room(&store, &state).await;
    kv.sadd(keys::room_index(), "gone-room").await;
    let mut ids: Vec<String> = store
        .admin
        .list_room_states()
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    ids.sort();
    assert_eq!(ids, vec!["r1"]);
}

#[tokio::test]
async fn delete_clears_the_room_and_its_owner_index_member() {
    let (store, _kv) = stores().await;
    let rooms = [
        create_room_state("r1", "u1", OwnerKind::User, 1000),
        create_room_state("r2", "u1", OwnerKind::User, 2000),
        create_room_state("r3", "a9", OwnerKind::Anonymous, 3000),
    ];
    for state in &rooms {
        put_room(&store, state).await;
        register(&store, state).await;
    }
    assert!(owner_listed(&store, "u1", "r1").await);
    assert!(
        !owner_listed(&store, "a9", "r3").await,
        "anonymous rooms are never indexed"
    );

    let actor = Caller::Account {
        user_id: "u1".to_owned(),
        site_role: SiteRole::User,
    };
    assert_eq!(
        delete_room(&store.live, &store.rooms, &store.audit, "r1", &actor)
            .await
            .unwrap(),
        DeleteOutcome::Deleted
    );
    assert!(!store.live.slug_indexed("r1").await.expect("index read"));
    assert!(
        !owner_listed(&store, "u1", "r1").await,
        "delete removes the owner member"
    );
    assert!(
        owner_listed(&store, "u1", "r2").await,
        "other rooms of the owner stay"
    );
}
