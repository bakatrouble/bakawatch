//! Index-backed listings: account, owner-room, and room listings all read
//! the sets and never scan.

use bakasync_api::auth::accounts::{RegisterOutcome, new_uid, register_account};
use bakasync_api::auth::oidc_identity::{NewOidcAccount, OidcStore};
use bakasync_api::routes::rest::admin_store::AdminBackend;
use bakasync_ws::realtime::state::{OwnerKind, create_room_state};

use super::backend::*;

#[tokio::test]
async fn account_list_comes_from_the_index_without_scan() {
    let backend = FakeIndexedBackend::default();
    for name in ["Zed", "amy"] {
        assert!(matches!(
            register_account(&backend, name, "hash").await.unwrap(),
            RegisterOutcome::Created { .. }
        ));
    }
    let uid = new_uid();
    backend
        .accounts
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
    assert_eq!(
        backend
            .accounts
            .set_members(bakasync_store::valkey::keys::user_index())
            .len(),
        3
    );
    assert_eq!(backend.scan_count(), 0, "account listing must not SCAN");
    // The recorder works: a scan would have been counted.
    let probe = FakeIndexedBackend::default();
    assert_eq!(
        probe.scan_keys("user:name:*"),
        [] as [std::string::String; 0]
    );
    assert_eq!(probe.scan_count(), 1);
}

#[tokio::test]
async fn owned_rooms_come_from_the_owner_index() {
    let backend = FakeIndexedBackend::default();
    backend.put_room(&create_room_state("r1", "u1", OwnerKind::User, 1000));
    backend.put_room(&create_room_state("r4", "u1", OwnerKind::User, 4000));
    backend.put_room(&create_room_state("r2", "u2", OwnerKind::User, 2000));
    backend.put_room(&create_room_state("r3", "u1", OwnerKind::Anonymous, 3000));
    // Stale member with no state behind it: skipped.
    {
        let mut members = backend.owner_rooms.lock().unwrap();
        members
            .entry("u1".to_owned())
            .or_default()
            .insert("gone-room".to_owned());
    }
    assert!(backend.owner_rooms.lock().unwrap()["u1"].contains("r1"));

    let mut mine: Vec<String> = backend
        .list_owned_room_states("u1")
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    mine.sort();
    assert_eq!(mine, vec!["r1", "r4"]);
    let theirs: Vec<String> = backend
        .list_owned_room_states("u2")
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    assert_eq!(theirs, vec!["r2"]);
    assert_eq!(
        backend.list_owned_room_states("nobody").await.unwrap(),
        [] as [bakasync_domain::state::RoomState; 0]
    );
    assert_eq!(backend.scan_count(), 0, "owner listing must not SCAN");
}

#[tokio::test]
async fn room_list_reads_the_index_and_skips_ghosts() {
    let backend = FakeIndexedBackend::default();
    backend.put_room(&create_room_state("r1", "u1", OwnerKind::User, 1000));
    backend.index.lock().unwrap().insert("gone-room".to_owned());
    let mut ids: Vec<String> = backend
        .list_room_states()
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    ids.sort();
    assert_eq!(ids, vec!["r1"]);
    assert_eq!(backend.scan_count(), 0, "room listing must not SCAN");
}
