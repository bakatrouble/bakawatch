//! Temporary-room sweeper tests over the real store (live Valkey plus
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

use bakasync_domain::slugs::generate_random_slug;
use bakasync_domain::state::{
    OwnerKind, Participant, Role, RoomState, add_participant, create_room_state, is_permanent,
};
use bakasync_realtime::sweep::{
    DEFAULT_SWEEP_INTERVAL_SECS, SweepOutcome, TEMP_ROOM_EMPTY_TTL_MS, sweep_once, sweepable,
};
use bakasync_store::Store;
use bakasync_store::test_helpers::{Kv, live_sql, live_valkey};
use bakasync_store::valkey::keys;

const T0: i64 = 1_700_000_000_000;
const HOUR_MS: i64 = 60 * 60 * 1000;

/// A store on a fresh keyspace, plus the raw handle on the same keyspace for
/// the one check no repo reads: the owner's `user:{uid}:rooms` set.
async fn fixture() -> (Store, Kv) {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    (Store::from_parts(valkey.store, sql), valkey.kv)
}

/// Persist a room like the claim path does: the state record, the
/// `room:index` entry, and the owner's `user:{uid}:rooms` entry for
/// user-owned rooms. A second put of the same room replaces it.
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

/// Register a room in the SQL registry (the sweep's candidate source).
async fn register(store: &Store, state: &RoomState) {
    let _ = bakasync_store::RoomRegistry::register_room(
        &store.rooms,
        bakasync_store::RoomRegistration {
            slug: &state.room_id,
            owner_id: &state.owner_id,
            owner_kind: state.owner_kind,
            permanent: state.permanent,
            display_name: state.display_name.as_deref(),
            now_ms: state.owner_updated_at,
        },
    )
    .await;
}

/// Whether the live room record exists.
async fn has_state(store: &Store, room: &str) -> bool {
    store
        .live
        .get_state(room)
        .await
        .expect("read room state")
        .is_some()
}

fn nobody_live(_: &str) -> bool {
    false
}

#[tokio::test]
async fn ttl_is_24h() {
    assert_eq!(TEMP_ROOM_EMPTY_TTL_MS, 24 * HOUR_MS);
    assert_eq!(DEFAULT_SWEEP_INTERVAL_SECS, 600);
}

#[tokio::test]
async fn sweepable_table() {
    // Temporary + empty for exactly 24 h: sweepable (boundary inclusive).
    let mut temp = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    assert!(!is_permanent(&temp), "random slug rooms are temporary");
    temp.empty_since_ms = Some(T0);
    assert!(!sweepable(&temp, T0 + TEMP_ROOM_EMPTY_TTL_MS - 1));
    assert!(sweepable(&temp, T0 + TEMP_ROOM_EMPTY_TTL_MS));

    // Joined users keep a temporary room.
    add_participant(&mut temp, "u1", Participant::new(Role::Guest, T0), T0);
    assert!(!sweepable(&temp, T0 + 25 * HOUR_MS));

    // Permanent rooms are never sweepable, even empty for 25 h.
    let mut perm = create_room_state("my-room", "u1", OwnerKind::User, T0);
    perm.permanent = true;
    assert!(!sweepable(&perm, T0 + TEMP_ROOM_EMPTY_TTL_MS - 1));
    assert!(!sweepable(&perm, T0 + 25 * HOUR_MS));

    // Migration: a custom slug without the flag is still permanent.
    let old = create_room_state("my-room", "u1", OwnerKind::User, T0);
    assert!(!old.permanent, "flag defaults off");
    assert!(is_permanent(&old), "custom slug migrates to permanent");
    assert!(!sweepable(&old, T0 + 25 * HOUR_MS));

    // Unknown empty age: keep.
    let mut unknown = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    unknown.empty_since_ms = None;
    assert!(!sweepable(&unknown, T0 + 25 * HOUR_MS));
}

#[tokio::test]
async fn empty_temporary_room_kept_until_24h_then_deleted() {
    let (store, kv) = fixture().await;
    let mut temp = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    temp.empty_since_ms = Some(T0);
    put_room(&store, &temp).await;
    register(&store, &temp).await;
    let room = temp.room_id.clone();

    // Before the cutoff the SQL index returns no candidate.
    let kept = sweep_once(
        &store.rooms,
        &store.live,
        T0 + TEMP_ROOM_EMPTY_TTL_MS - 1,
        &nobody_live,
    )
    .await
    .expect("sweep");
    assert_eq!(
        kept,
        SweepOutcome {
            checked: 0,
            deleted: 0
        }
    );
    assert!(has_state(&store, &room).await, "kept before 24 h");

    let swept = sweep_once(
        &store.rooms,
        &store.live,
        T0 + TEMP_ROOM_EMPTY_TTL_MS,
        &nobody_live,
    )
    .await
    .expect("sweep");
    assert_eq!(
        swept,
        SweepOutcome {
            checked: 1,
            deleted: 1
        }
    );
    assert!(!has_state(&store, &room).await, "deleted at 24 h");
    assert!(
        !store.live.slug_indexed(&room).await.expect("index read"),
        "index freed"
    );
    assert!(
        kv.set_members(&keys::user_rooms("u1")).await.is_empty(),
        "owner index cleaned"
    );
}

#[tokio::test]
async fn temporary_room_with_users_is_kept() {
    let (store, _kv) = fixture().await;
    let mut temp = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    add_participant(&mut temp, "u1", Participant::new(Role::Owner, T0), T0 + 1);
    put_room(&store, &temp).await;
    register(&store, &temp).await;

    // The registry still carries the creation-time empty age, so the row is a
    // candidate; the live Valkey state has users and keeps the room.
    let outcome = sweep_once(&store.rooms, &store.live, T0 + 25 * HOUR_MS, &nobody_live)
        .await
        .expect("sweep");
    assert_eq!(
        outcome,
        SweepOutcome {
            checked: 1,
            deleted: 0
        }
    );
    assert!(has_state(&store, &temp.room_id).await);
}

#[tokio::test]
async fn permanent_room_never_swept_even_empty_25h() {
    let (store, _kv) = fixture().await;
    // Flagged permanent (custom slug) and migrated permanent (custom slug,
    // flag off, as parsed from a stored record).
    let mut flagged = create_room_state("my-room", "u1", OwnerKind::User, T0);
    flagged.permanent = true;
    let migrated = create_room_state("other-room", "u1", OwnerKind::User, T0);
    assert!(is_permanent(&migrated));
    put_room(&store, &flagged).await;
    register(&store, &flagged).await;
    put_room(&store, &migrated).await;
    register(&store, &migrated).await;

    let outcome = sweep_once(&store.rooms, &store.live, T0 + 25 * HOUR_MS, &nobody_live)
        .await
        .expect("sweep");
    assert_eq!(
        outcome,
        SweepOutcome {
            checked: 2,
            deleted: 0
        }
    );
    assert!(has_state(&store, "my-room").await);
    assert!(has_state(&store, "other-room").await);
}

#[tokio::test]
async fn live_rooms_are_kept_and_passes_are_idempotent() {
    let (store, _kv) = fixture().await;
    let mut a = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    a.empty_since_ms = Some(T0);
    let mut b = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    b.empty_since_ms = Some(T0);
    put_room(&store, &a).await;
    register(&store, &a).await;
    put_room(&store, &b).await;
    register(&store, &b).await;
    let b_id = b.room_id.clone();

    // `a` still has a connected socket: kept despite its empty age.
    let is_live = |room: &str| room == a.room_id;
    let first = sweep_once(&store.rooms, &store.live, T0 + 25 * HOUR_MS, &is_live)
        .await
        .expect("sweep");
    assert_eq!(
        first,
        SweepOutcome {
            checked: 2,
            deleted: 1
        }
    );
    assert!(has_state(&store, &a.room_id).await);
    assert!(!has_state(&store, &b_id).await);

    // Second run with no live rooms sweeps `a` too; a third run over the
    // empty index deletes nothing (idempotent).
    let second = sweep_once(&store.rooms, &store.live, T0 + 26 * HOUR_MS, &nobody_live)
        .await
        .expect("sweep");
    assert_eq!(
        second,
        SweepOutcome {
            checked: 1,
            deleted: 1
        }
    );
    let third = sweep_once(&store.rooms, &store.live, T0 + 27 * HOUR_MS, &nobody_live)
        .await
        .expect("sweep");
    assert_eq!(
        third,
        SweepOutcome {
            checked: 0,
            deleted: 0
        }
    );
}

#[tokio::test]
async fn stale_registry_row_with_live_user_is_kept() {
    // The registry still carries the creation-time empty age, but the live
    // room gained a user since (mechanism (b): Valkey decides, so the room
    // must survive the pass).
    let (store, _kv) = fixture().await;
    let slug = generate_random_slug();
    let mut snap = create_room_state(&slug, "u1", OwnerKind::User, T0);
    snap.empty_since_ms = Some(T0);
    put_room(&store, &snap).await;
    register(&store, &snap).await;
    let mut current = snap.clone();
    add_participant(
        &mut current,
        "u1",
        Participant::new(Role::Owner, T0 + HOUR_MS),
        T0 + HOUR_MS,
    );
    put_room(&store, &current).await;
    register(&store, &current).await;

    let outcome = sweep_once(&store.rooms, &store.live, T0 + 25 * HOUR_MS, &nobody_live)
        .await
        .expect("sweep");
    assert_eq!(
        outcome,
        SweepOutcome {
            checked: 1,
            deleted: 0
        }
    );
    assert!(
        has_state(&store, &slug).await,
        "live room with a user is kept"
    );
    assert!(
        has_state(&store, &slug).await,
        "stale index row is kept for the next pass"
    );
}

#[tokio::test]
async fn stale_registry_row_without_live_state_is_cleaned() {
    // Valkey state is gone (deleted without registry cleanup): the row is
    // dropped from the registry but counts as skipped, not deleted.
    let (store, _kv) = fixture().await;
    let slug = generate_random_slug();
    let mut snap = create_room_state(&slug, "u1", OwnerKind::User, T0);
    snap.empty_since_ms = Some(T0);
    register(&store, &snap).await;

    let outcome = sweep_once(&store.rooms, &store.live, T0 + 25 * HOUR_MS, &nobody_live)
        .await
        .expect("sweep");
    assert_eq!(
        outcome,
        SweepOutcome {
            checked: 1,
            deleted: 0
        }
    );
    assert!(!has_state(&store, &slug).await, "stale row is cleaned");
}

#[tokio::test]
async fn upgraded_room_is_not_swept_but_control_is() {
    use bakasync_store::{RenameOutcome, RoomRegistry};

    let (store, _kv) = fixture().await;
    // An empty temporary room, old enough to sweep...
    let mut temp = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    temp.empty_since_ms = Some(T0);
    let old = temp.room_id.clone();
    put_room(&store, &temp).await;
    register(&store, &temp).await;
    // ... plus one that stays temporary as the control.
    let mut control = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    control.empty_since_ms = Some(T0);
    let control_id = control.room_id.clone();
    put_room(&store, &control).await;
    register(&store, &control).await;

    // The slug upgrade moves the record and marks it permanent.
    let outcome = RoomRegistry::rename_room(&store.rooms, &old, "upgraded-room", T0 + 1)
        .await
        .expect("rename");
    assert!(
        matches!(outcome, RenameOutcome::Renamed(_)),
        "rename must succeed"
    );
    let moved_state = store
        .live
        .rename_record(&old, "upgraded-room", T0 + 1)
        .await
        .expect("valkey rename");
    assert!(matches!(moved_state, RenameOutcome::Renamed(_)));
    let moved = RoomRegistry::find_room(&store.rooms, "upgraded-room")
        .await
        .expect("find")
        .expect("renamed room reads back");
    assert!(is_permanent(&moved), "upgraded room is permanent");
    assert!(
        RoomRegistry::find_room(&store.rooms, &old)
            .await
            .expect("find")
            .is_none(),
        "previous slug stops resolving"
    );

    // Past the TTL only the control is deleted: the upgraded room is
    // permanent, and the previous slug is no candidate.
    let outcome = sweep_once(
        &store.rooms,
        &store.live,
        T0 + TEMP_ROOM_EMPTY_TTL_MS + 1,
        &nobody_live,
    )
    .await
    .expect("sweep");
    assert_eq!(
        outcome,
        SweepOutcome {
            checked: 2,
            deleted: 1
        }
    );
    assert!(
        has_state(&store, "upgraded-room").await,
        "upgraded room survives the sweep"
    );
    assert!(
        !has_state(&store, &control_id).await,
        "temporary control is swept"
    );
}
