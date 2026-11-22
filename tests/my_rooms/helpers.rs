//! Call plumbing shared by the `my_rooms` scenarios: register an account
//! and drive the handler directly.

use axum::http::StatusCode;
use serde_json::Value;
use tower_sessions::{MemoryStore, Session};

use bakasync_api::routes::my_rooms::{MyRoomsState, list_my_rooms};
use bakasync_auth::sessions::{login_session, test_session};
use bakasync_domain::accounts::{RegisterOutcome, register_account};

use bakasync_domain::state::RoomState;
use bakasync_store::RoomRegistration;
use bakasync_store::RoomRegistry;
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::{Kv, LiveValkey, live_sql, live_valkey};
use bakasync_store::valkey::keys;

/// Both stores for one test; the Valkey guard lives as long as the value.
pub(crate) async fn stores() -> (LiveValkey, SqlStore) {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    (valkey, sql)
}

/// Write a room the way the claim path does (state JSON, `room:index`, the
/// owner's index member) and register it in the SQL registry My Rooms reads.
pub(crate) async fn put_room(valkey: &LiveValkey, sql: &SqlStore, state: &RoomState) {
    let kv: &Kv = &valkey.kv;
    kv.set(
        &keys::room_state(&state.room_id),
        &serde_json::to_string(state).expect("state serializes"),
    )
    .await;
    kv.sadd(keys::room_index(), &state.room_id).await;
    if state.owner_kind == bakasync_domain::state::OwnerKind::User {
        kv.sadd(&keys::user_rooms(&state.owner_id), &state.room_id)
            .await;
    }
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

pub(crate) async fn account_in(backend: &SqlStore, username: &str) -> (Session, String) {
    let uid = match register_account(backend, username, "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    (session, uid)
}

pub(crate) async fn call(backend: SqlStore, session: Session) -> (StatusCode, Value) {
    let state = MyRoomsState::new(backend);
    let response = list_my_rooms(axum::extract::State(state), session).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).expect("json body"))
}
