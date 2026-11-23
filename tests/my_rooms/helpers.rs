//! Call plumbing shared by the `my_rooms` scenarios: register an account
//! and drive the handler directly.

use axum::http::StatusCode;
use serde_json::Value;
use tower_sessions::{MemoryStore, Session};

use bakawatch_api::routes::my_rooms::{MyRoomsState, list_my_rooms};
use bakawatch_auth::sessions::{login_session, test_session};
use bakawatch_store::accounts::{RegisterOutcome, register_account};

use bakawatch_schema::room::RoomState;
use bakawatch_store::RoomRegistration;
use bakawatch_store::RoomRegistry;
use bakawatch_store::Store;
use bakawatch_store::test_helpers::live_store;

/// The full store for one test, on a fresh keyspace and registry.
pub(crate) async fn stores() -> Store {
    live_store().await
}

/// Write a room the way the claim path does (state record, `room:index`,
/// the owner's index member) and register it in the SQL registry My Rooms
/// reads.
pub(crate) async fn put_room(store: &Store, state: &RoomState) {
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

pub(crate) async fn account_in(store: &Store, username: &str) -> (Session, String) {
    let uid = match register_account(&store.accounts, username, "hash")
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    (session, uid)
}

pub(crate) async fn call(store: Store, session: Session) -> (StatusCode, Value) {
    let state = MyRoomsState::new(store);
    let response = list_my_rooms(axum::extract::State(state), session).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).expect("json body"))
}
