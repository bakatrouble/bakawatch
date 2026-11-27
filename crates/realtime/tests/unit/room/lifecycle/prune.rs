//! Owner succession on prune, against live Valkey and the SQL repos.

use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::room::lifecycle::prune::{OWNER_PRUNE_GRACE_MS, PruneOutcome, prune_once};
use bakawatch_realtime::room::ownership::OWNERSHIP_TRANSFERRED_ACTION;
use bakawatch_realtime::room::state::{add_participant, now_ms};
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::action_detail::{
    ActionLogDetail, OwnershipTransferredDetail, StoredActionLogDetail, TransferReason,
};
use bakawatch_schema::room::{OwnerKind, Participant, Role, RoomState, create_room_state};
use bakawatch_store::Store;

const LOG_LIMIT: u32 = 500;

/// Owner `owner-1`, plus moderator `mod-1` and guest `guest-1` when
/// `others` is set. Anonymous owners resolve without an account row.
async fn seed(store: &Store, room: &str, owner_kind: OwnerKind, others: bool) {
    let mut record = create_room_state(room, "owner-1", owner_kind, 1_700_000_000_000);
    add_participant(
        &mut record,
        "owner-1",
        Participant::new(Role::Owner, from_unix_millis(10)),
        1,
    );
    if others {
        add_participant(
            &mut record,
            "mod-1",
            Participant::new(Role::Moderator, from_unix_millis(20)),
            2,
        );
        add_participant(
            &mut record,
            "guest-1",
            Participant::new(Role::Guest, from_unix_millis(30)),
            3,
        );
    }
    store.live.put_state(&record).await.expect("seed");
}

/// The owner's last socket leaves: the same path the hub takes.
async fn owner_leaves(store: &Store, room: &str) {
    let hub = RoomHub::new(store.clone());
    hub.note_participants_left(&[(room.to_owned(), "owner-1".to_owned())])
        .await;
}

async fn stored(store: &Store, room: &str) -> RoomState {
    store
        .live
        .get_state(room)
        .await
        .expect("read")
        .expect("room kept")
}

/// A time past the grace window measured from now.
fn past_grace() -> i64 {
    now_ms() + OWNER_PRUNE_GRACE_MS + 1_000
}

async fn queued(store: &Store) -> Vec<String> {
    store
        .live
        .pending_prunes_due(i64::MAX, 100)
        .await
        .expect("queue read")
}

#[tokio::test]
async fn owner_gone_past_grace_hands_over_to_moderator_and_logs_it() {
    let room = "prune-handover";
    let store = bakawatch_store::test_helpers::live_store().await;
    seed(&store, room, OwnerKind::Anonymous, true).await;
    owner_leaves(&store, room).await;
    assert_eq!(queued(&store).await, [room]);

    let early = prune_once(&store, now_ms(), LOG_LIMIT)
        .await
        .expect("early pass");
    assert_eq!(early, PruneOutcome::default(), "grace not over yet");
    assert_eq!(stored(&store, room).await.owner_id, "owner-1");

    let outcome = prune_once(&store, past_grace(), LOG_LIMIT)
        .await
        .expect("pass");
    assert_eq!(
        outcome,
        PruneOutcome {
            due: 1,
            transferred: 1
        }
    );

    let after = stored(&store, room).await;
    assert_eq!(after.owner_id, "mod-1");
    assert_eq!(after.participants["mod-1"].role, Role::Owner);
    let entry = after.action_log.last().expect("transfer logged");
    assert_eq!(entry.action, OWNERSHIP_TRANSFERRED_ACTION);
    assert_eq!(
        entry.detail,
        Some(StoredActionLogDetail::Known(
            ActionLogDetail::OwnershipTransferred(OwnershipTransferredDetail {
                previous_owner_id: "owner-1".to_owned(),
                new_owner_id: "mod-1".to_owned(),
                reason: Some(TransferReason::Prune),
            })
        )),
        "the prune path logs the transfer detail"
    );
    assert!(
        queued(&store).await.is_empty(),
        "settled rooms leave the queue"
    );
}

#[tokio::test]
async fn owner_account_removed_is_due_at_once() {
    // A user owner with no account row: the removal is already final, so the
    // room is due at the departure instant instead of after the grace.
    let room = "prune-account-gone";
    let store = bakawatch_store::test_helpers::live_store().await;
    seed(&store, room, OwnerKind::User, true).await;
    owner_leaves(&store, room).await;

    let outcome = prune_once(&store, now_ms(), LOG_LIMIT).await.expect("pass");
    assert_eq!(
        outcome,
        PruneOutcome {
            due: 1,
            transferred: 1
        }
    );
    let after = stored(&store, room).await;
    assert_eq!(after.owner_id, "mod-1");
    assert_eq!(
        after.action_log.last().map(|e| e.action.as_str()),
        Some(OWNERSHIP_TRANSFERRED_ACTION)
    );
}

#[tokio::test]
async fn owner_gone_without_successor_keeps_owner_and_clears_queue() {
    let room = "prune-no-successor";
    let store = bakawatch_store::test_helpers::live_store().await;
    seed(&store, room, OwnerKind::Anonymous, false).await;
    owner_leaves(&store, room).await;

    let outcome = prune_once(&store, past_grace(), LOG_LIMIT)
        .await
        .expect("pass");
    assert_eq!(
        outcome,
        PruneOutcome {
            due: 1,
            transferred: 0
        }
    );
    let after = stored(&store, room).await;
    assert_eq!(after.owner_id, "owner-1");
    assert!(after.action_log.is_empty(), "nothing moved, nothing logged");
    assert!(queued(&store).await.is_empty());
}

#[tokio::test]
async fn owner_back_before_grace_ends_keeps_owner() {
    let room = "prune-owner-back";
    let store = bakawatch_store::test_helpers::live_store().await;
    seed(&store, room, OwnerKind::Anonymous, true).await;
    owner_leaves(&store, room).await;

    let mut rejoined = stored(&store, room).await;
    add_participant(
        &mut rejoined,
        "owner-1",
        Participant::new(Role::Owner, from_unix_millis(40)),
        now_ms(),
    );
    store.live.put_state(&rejoined).await.expect("rejoin");

    let outcome = prune_once(&store, past_grace(), LOG_LIMIT)
        .await
        .expect("pass");
    assert_eq!(outcome.transferred, 0);
    let after = stored(&store, room).await;
    assert_eq!(after.owner_id, "owner-1");
    assert!(after.action_log.is_empty());
    assert!(queued(&store).await.is_empty());
}
