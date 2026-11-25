//! Room deletion sweeps the room's local-media viewer capabilities (SYNC-271)
//! over the real store (live Valkey plus in-memory SQLite).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use bakawatch_media::local::{
    ValidateOutcome, issue_viewer_capability, validate_viewer_capability,
};
use bakawatch_realtime::room::lifecycle::delete::{DeleteOutcome, delete_room};
use bakawatch_schema::room::caller::{Caller, SiteRole};
use bakawatch_schema::room::{OwnerKind, RoomState, create_room_state};
use bakawatch_store::test_helpers::{Kv, live_sql, live_valkey};
use bakawatch_store::valkey::keys;
use bakawatch_store::{RoomRegistration, Store};

/// A store on a fresh keyspace, plus the raw handle on the same keyspace for
/// the viewer index set no repo reads.
async fn fixture() -> (Store, Kv) {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    (Store::from_parts(valkey.store, sql), valkey.kv)
}

/// Persist a room like the production join path does: the live record and
/// index through the slug claim, plus the SQL registry row deletion reads.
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

fn owner() -> Caller {
    Caller::Account {
        user_id: "owner-1".to_owned(),
        site_role: SiteRole::User,
    }
}

#[tokio::test]
async fn delete_sweeps_only_target_room_viewer_capabilities() {
    let (store, kv) = fixture().await;
    for room in ["r1", "r2"] {
        put_room(
            &store,
            &create_room_state(room, "owner-1", OwnerKind::User, 1),
        )
        .await;
    }
    let a = issue_viewer_capability(&store, "r1", "u1")
        .await
        .expect("issue a");
    let b = issue_viewer_capability(&store, "r1", "u2")
        .await
        .expect("issue b");
    let other = issue_viewer_capability(&store, "r2", "u1")
        .await
        .expect("issue other");
    assert_eq!(
        kv.set_members(&keys::viewer_room_members("r1")).await.len(),
        2
    );

    assert_eq!(
        delete_room(&store, "r1", &owner()).await,
        Ok(DeleteOutcome::Deleted)
    );

    for user in ["u1", "u2"] {
        assert!(!kv.has_key(&keys::viewer_capability("r1", user)).await);
    }
    assert!(!kv.has_key(&keys::viewer_room_members("r1")).await);
    for (user, token) in [("u1", &a), ("u2", &b)] {
        assert_eq!(
            validate_viewer_capability(&store, "r1", user, token, "10.0.0.7")
                .await
                .expect("validate deleted room"),
            ValidateOutcome::Invalid
        );
    }

    assert!(kv.has_key(&keys::viewer_capability("r2", "u1")).await);
    assert_eq!(
        kv.set_members(&keys::viewer_room_members("r2")).await,
        vec!["u1".to_owned()]
    );
    assert_eq!(
        validate_viewer_capability(&store, "r2", "u1", &other, "10.0.0.7")
            .await
            .expect("validate other room"),
        ValidateOutcome::Valid
    );
}
