use super::super::state::{
    OwnerKind, Participant, Role, add_participant, create_room_state, is_permanent,
};
use super::*;
use crate::realtime::slugs::generate_random_slug;
use crate::storage::valkey::keys;

use super::kevy_store::KevyStore;

const T0: i64 = 1_700_000_000_000;
const HOUR_MS: i64 = 60 * 60 * 1000;

/// Persist a room like the claim path does: state JSON by id,
/// `room:index` by id, plus the slug side-index (SYNC-186).
fn put_room(store: &KevyStore, state: &RoomState) {
    use crate::realtime::state::public_slug;
    let slug = public_slug(state).to_owned();
    store.set(
        &keys::room_state(&state.id),
        &serde_json::to_string(state).expect("state serializes"),
    );
    store.sadd(keys::room_index(), &state.id);
    store.set(&format!("room:slug:{slug}"), &state.id);
    store.set(&format!("room:id:{}", state.id), &slug);
}

fn nobody_live(_: &str) -> bool {
    false
}

#[test]
fn ttl_is_24h() {
    assert_eq!(TEMP_ROOM_EMPTY_TTL_MS, 24 * HOUR_MS);
    assert_eq!(DEFAULT_SWEEP_INTERVAL_SECS, 600);
}

#[test]
fn sweepable_table() {
    // Temporary + empty for exactly 24 h: sweepable (boundary inclusive).
    let mut temp = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    temp.permanent = false;
    assert!(!is_permanent(&temp), "flag decides permanence");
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

    // SYNC-186: no slug migration rule; a custom slug without the flag is
    // temporary and sweepable.
    let mut old = create_room_state("my-room", "u1", OwnerKind::User, T0);
    assert!(!old.permanent, "flag defaults off");
    assert!(!is_permanent(&old), "no migration rule");
    old.empty_since_ms = Some(T0);
    assert!(sweepable(&old, T0 + 25 * HOUR_MS));

    // Unknown empty age: keep.
    let mut unknown = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    unknown.empty_since_ms = None;
    assert!(!sweepable(&unknown, T0 + 25 * HOUR_MS));
}

#[tokio::test]
async fn empty_temporary_room_kept_until_24h_then_deleted() {
    let store = KevyStore::default();
    let mut temp = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    temp.empty_since_ms = Some(T0);
    put_room(&store, &temp);
    let room = temp.id.clone();

    // Before the cutoff the SQL index returns no candidate.
    let kept = sweep_once(
        &store,
        &store,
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
    assert!(store.has_key(&keys::room_state(&room)), "kept before 24 h");

    let swept = sweep_once(&store, &store, T0 + TEMP_ROOM_EMPTY_TTL_MS, &nobody_live)
        .await
        .expect("sweep");
    assert_eq!(
        swept,
        SweepOutcome {
            checked: 1,
            deleted: 1
        }
    );
    assert!(!store.has_key(&keys::room_state(&room)), "deleted at 24 h");
    assert!(
        store.set_members(keys::room_index()).is_empty(),
        "index freed"
    );
}

#[tokio::test]
async fn temporary_room_with_users_is_kept() {
    let store = KevyStore::default();
    let mut temp = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    add_participant(&mut temp, "u1", Participant::new(Role::Owner, T0), T0 + 1);
    put_room(&store, &temp);

    // The join cleared the empty age, so the room is not even a candidate.
    let outcome = sweep_once(&store, &store, T0 + 25 * HOUR_MS, &nobody_live)
        .await
        .expect("sweep");
    assert_eq!(
        outcome,
        SweepOutcome {
            checked: 0,
            deleted: 0
        }
    );
    assert!(store.has_key(&keys::room_state(&temp.id)));
}

#[tokio::test]
async fn permanent_room_never_swept_even_empty_25h() {
    let store = KevyStore::default();
    // Flagged permanent rooms survive; temporary ones are swept.
    let mut flagged = create_room_state("my-room", "u1", OwnerKind::User, T0);
    flagged.permanent = true;
    flagged.empty_since_ms = Some(T0);
    let mut other = create_room_state("other-room", "u1", OwnerKind::User, T0);
    other.permanent = true;
    other.empty_since_ms = Some(T0);
    put_room(&store, &flagged);
    put_room(&store, &other);

    let outcome = sweep_once(&store, &store, T0 + 25 * HOUR_MS, &nobody_live)
        .await
        .expect("sweep");
    assert_eq!(
        outcome,
        SweepOutcome {
            checked: 2,
            deleted: 0
        }
    );
    assert!(store.has_key(&keys::room_state(&flagged.id)));
    assert!(store.has_key(&keys::room_state(&other.id)));
}

#[tokio::test]
async fn live_rooms_are_kept_and_passes_are_idempotent() {
    let store = KevyStore::default();
    let mut a = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    a.empty_since_ms = Some(T0);
    let mut b = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    b.empty_since_ms = Some(T0);
    put_room(&store, &a);
    put_room(&store, &b);
    let b_id = b.id.clone();

    // `a` still has a connected socket: kept despite an old empty age.
    let is_live = |room: &str| room == a.id;
    let first = sweep_once(&store, &store, T0 + 25 * HOUR_MS, &is_live)
        .await
        .expect("sweep");
    assert_eq!(
        first,
        SweepOutcome {
            checked: 2,
            deleted: 1
        }
    );
    assert!(store.has_key(&keys::room_state(&a.id)));
    assert!(!store.has_key(&keys::room_state(&b_id)));

    // Second run with no live rooms sweeps `a` too; a third run over the
    // empty index deletes nothing (idempotent).
    let second = sweep_once(&store, &store, T0 + 26 * HOUR_MS, &nobody_live)
        .await
        .expect("sweep");
    assert_eq!(
        second,
        SweepOutcome {
            checked: 1,
            deleted: 1
        }
    );
    let third = sweep_once(&store, &store, T0 + 27 * HOUR_MS, &nobody_live)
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
    let registry = KevyStore::default();
    let live = KevyStore::default();
    let slug = generate_random_slug();
    let mut snap = create_room_state(&slug, "u1", OwnerKind::User, T0);
    snap.empty_since_ms = Some(T0);
    put_room(&registry, &snap);
    let mut current = snap.clone();
    add_participant(
        &mut current,
        "u1",
        Participant::new(Role::Owner, T0 + HOUR_MS),
        T0 + HOUR_MS,
    );
    put_room(&live, &current);

    let outcome = sweep_once(&registry, &live, T0 + 25 * HOUR_MS, &nobody_live)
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
        live.has_key(&keys::room_state(&slug)),
        "live room with a user is kept"
    );
    assert!(
        registry.has_key(&keys::room_state(&slug)),
        "stale index row is kept for the next pass"
    );
}

#[tokio::test]
async fn stale_registry_row_without_live_state_is_cleaned() {
    // Valkey state is gone (deleted without registry cleanup): the row is
    // dropped from the registry but counts as skipped, not deleted.
    let registry = KevyStore::default();
    let live = KevyStore::default();
    let slug = generate_random_slug();
    let mut snap = create_room_state(&slug, "u1", OwnerKind::User, T0);
    snap.empty_since_ms = Some(T0);
    put_room(&registry, &snap);

    let outcome = sweep_once(&registry, &live, T0 + 25 * HOUR_MS, &nobody_live)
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
        !registry.has_key(&keys::room_state(&slug)),
        "stale row is cleaned"
    );
}

#[tokio::test]
async fn upgraded_room_is_not_swept_but_control_is() {
    use crate::storage::{RenameOutcome, RoomRegistry};

    let store = KevyStore::default();
    // An empty temporary room, old enough to sweep...
    let mut temp = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    temp.empty_since_ms = Some(T0);
    let old = temp.id.clone();
    put_room(&store, &temp);
    // ... plus one that stays temporary as the control.
    let mut control = create_room_state(&generate_random_slug(), "u1", OwnerKind::User, T0);
    control.empty_since_ms = Some(T0);
    let control_id = control.id.clone();
    put_room(&store, &control);

    // The SYNC-186 upgrade moves the slug index and marks it permanent;
    // the Valkey record stays under its id (no key move).
    let outcome = store
        .rename_room(&old, "upgraded-room", T0 + 1)
        .await
        .expect("rename");
    assert!(
        matches!(outcome, RenameOutcome::Renamed),
        "rename must succeed"
    );
    let moved = store
        .find_room("upgraded-room")
        .await
        .expect("find")
        .expect("renamed room reads back");
    assert!(is_permanent(&moved), "upgraded room is permanent");
    assert_eq!(moved.id, old, "rename keeps the internal id");
    assert!(
        store.find_room(&old).await.expect("find").is_none(),
        "old slug stops resolving"
    );

    // Past the TTL only the control is deleted: the upgraded room is
    // permanent, and the old slug is no candidate.
    let outcome = sweep_once(
        &store,
        &store,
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
        store.has_key(&keys::room_state(&moved.id)),
        "upgraded room survives the sweep"
    );
    assert!(
        !store.has_key(&keys::room_state(&control_id)),
        "temporary control is swept"
    );
}
