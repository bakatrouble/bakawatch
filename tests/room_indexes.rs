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

use bakasync_domain::accounts::{RegisterOutcome, new_uid, register_account};
use bakasync_domain::caller::{Caller, SiteRole};
use bakasync_domain::identities::{NewOidcAccount, OidcStore};
use bakasync_domain::state::{OwnerKind, RoomState, create_room_state};
use bakasync_realtime::delete::{DeleteOutcome, delete_room};
use bakasync_store::admin::AdminBackend;
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::{Kv, LiveValkey, live_sql, live_valkey};
use bakasync_store::valkey::keys;
use bakasync_store::{RoomRegistration, RoomRegistry};

/// Write a room's state and its Valkey index entries the way the claim path
/// does: state JSON, `room:index`, and the owner member for user-owned rooms.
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

/// Register a room in the SQL registry (My Rooms and owner listings read it).
async fn register(sql: &SqlStore, state: &RoomState) {
    RoomRegistry::register_room(
        sql,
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

/// Both stores for one test; the Valkey guard lives as long as the value.
async fn stores() -> (LiveValkey, SqlStore) {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    (valkey, sql)
}

#[tokio::test]
async fn account_list_comes_from_the_store() {
    let (_valkey, backend) = stores().await;
    for name in ["Zed", "amy"] {
        assert!(matches!(
            register_account(&backend, name, "hash").await.unwrap(),
            RegisterOutcome::Created { .. }
        ));
    }
    let uid = new_uid();
    backend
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
    let rows = backend.list_accounts().await.unwrap();
    let names: Vec<&str> = rows.iter().map(|row| row.username.as_str()).collect();
    assert_eq!(names, vec!["amy", "Moe", "Zed"]);
}

#[tokio::test]
async fn owned_rooms_come_from_the_registry() {
    let (valkey, backend) = stores().await;
    let rooms = [
        create_room_state("r1", "u1", OwnerKind::User, 1000),
        create_room_state("r4", "u1", OwnerKind::User, 4000),
        create_room_state("r2", "u2", OwnerKind::User, 2000),
        create_room_state("r3", "u1", OwnerKind::Anonymous, 3000),
    ];
    for state in &rooms {
        put_room(&valkey.kv, state).await;
        register(&backend, state).await;
    }
    let mut mine: Vec<String> = backend
        .list_owned_rooms("u1")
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
    let theirs: Vec<String> = backend
        .list_owned_rooms("u2")
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    assert_eq!(theirs, vec!["r2"]);
    let none: Vec<String> = Vec::new();
    let nobody: Vec<String> = backend
        .list_owned_rooms("nobody")
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    assert_eq!(nobody, none);
}

#[tokio::test]
async fn room_list_skips_index_entries_without_state() {
    let (valkey, backend) = stores().await;
    let state = create_room_state("r1", "u1", OwnerKind::User, 1000);
    put_room(&valkey.kv, &state).await;
    valkey.kv.sadd(keys::room_index(), "gone-room").await;
    let mut ids: Vec<String> = backend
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
    let (valkey, backend) = stores().await;
    let rooms = [
        create_room_state("r1", "u1", OwnerKind::User, 1000),
        create_room_state("r2", "u1", OwnerKind::User, 2000),
        create_room_state("r3", "a9", OwnerKind::Anonymous, 3000),
    ];
    for state in &rooms {
        put_room(&valkey.kv, state).await;
        register(&backend, state).await;
    }
    assert!(
        valkey
            .kv
            .set_members(&keys::user_rooms("u1"))
            .await
            .contains(&"r1".to_owned())
    );
    assert!(
        !valkey
            .kv
            .set_members(&keys::user_rooms("a9"))
            .await
            .contains(&"r3".to_owned()),
        "anonymous rooms are never indexed"
    );

    let actor = Caller::Account {
        user_id: "u1".to_owned(),
        site_role: SiteRole::User,
    };
    assert_eq!(
        delete_room(&valkey.store, &backend, "r1", &actor)
            .await
            .unwrap(),
        DeleteOutcome::Deleted
    );
    assert!(
        !valkey
            .kv
            .set_members(keys::room_index())
            .await
            .contains(&"r1".to_owned())
    );
    assert!(
        !valkey
            .kv
            .set_members(&keys::user_rooms("u1"))
            .await
            .contains(&"r1".to_owned()),
        "delete removes the owner member"
    );
    assert!(
        valkey
            .kv
            .set_members(&keys::user_rooms("u1"))
            .await
            .contains(&"r2".to_owned()),
        "other rooms of the owner stay"
    );
}
