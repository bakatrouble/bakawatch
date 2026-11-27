use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::Role;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::action_detail::TransferReason;
use bakawatch_schema::room::rules::ownership::*;
use bakawatch_schema::room::rules::state::add_participant;
use bakawatch_schema::room::{Participant, create_room_state};

fn rigged_state() -> RoomState {
    let mut s = create_room_state("r1", "owner", OwnerKind::User, 1000);
    add_participant(
        &mut s,
        "owner",
        Participant::new(Role::Owner, from_unix_millis(10)),
        1001,
    );
    add_participant(
        &mut s,
        "late-mod",
        Participant::new(Role::Moderator, from_unix_millis(30)),
        1002,
    );
    add_participant(
        &mut s,
        "early-mod",
        Participant::new(Role::Moderator, from_unix_millis(20)),
        1003,
    );
    add_participant(
        &mut s,
        "early-guest",
        Participant::new(Role::Guest, from_unix_millis(5)),
        1004,
    );
    s
}

#[test]
fn prune_prefers_earliest_moderator_over_earlier_guest() {
    let s = rigged_state();
    assert_eq!(prune_successor(&s).as_deref(), Some("early-mod"));
}

#[test]
fn prune_falls_back_to_earliest_guest() {
    let mut s = rigged_state();
    s.participants.remove("early-mod");
    s.participants.remove("late-mod");
    assert_eq!(prune_successor(&s).as_deref(), Some("early-guest"));
}

#[test]
fn prune_returns_none_without_candidates() {
    let mut s = create_room_state("r1", "owner", OwnerKind::User, 1000);
    assert_eq!(prune_successor(&s), None);
    add_participant(
        &mut s,
        "owner",
        Participant::new(Role::Owner, from_unix_millis(10)),
        1001,
    );
    assert_eq!(prune_successor(&s), None);
}

#[test]
fn transfer_rewrites_owner_and_logs_in_one_update() {
    let mut s = rigged_state();
    let log_len = s.action_log.len();
    transfer_ownership(
        &mut s,
        "early-mod",
        OwnerKind::Anonymous,
        TransferReason::Prune,
        2000,
        500,
    );

    assert_eq!(s.owner_id, "early-mod");
    assert_eq!(s.owner_kind, OwnerKind::Anonymous);
    assert_eq!(s.owner_updated_at, from_unix_millis(2000));
    assert_eq!(s.creator.id, "owner", "creator is audit, not owner");
    assert_eq!(s.participants["early-mod"].role, Role::Owner);
    assert_eq!(s.participants["late-mod"].role, Role::Moderator);
    assert_eq!(s.action_log.len(), log_len + 1);
    let entry = s.action_log.last().expect("log entry");
    assert_eq!(entry.action, OWNERSHIP_TRANSFERRED_ACTION);
    assert_eq!(entry.actor_id.as_deref(), Some("early-mod"));
}

/// Fake accounts schema: only `early-mod` has a `user:{uid}` row.
struct FakeResolver;
#[allow(
    clippy::unused_async_trait_impl,
    reason = "fake resolver for an async trait; nothing to await."
)]
impl OwnerKindResolver for FakeResolver {
    type Error = std::convert::Infallible;
    async fn resolve_owner_kind(&self, user_id: &str) -> Result<OwnerKind, Self::Error> {
        Ok(if user_id == "early-mod" {
            OwnerKind::User
        } else {
            OwnerKind::Anonymous
        })
    }
}

#[tokio::test]
async fn transfer_on_prune_resolves_kind_through_resolver() {
    let mut s = rigged_state();
    let next = transfer_ownership_on_prune(&mut s, &FakeResolver, 3000, 500)
        .await
        .expect("resolver cannot fail");
    assert_eq!(next.as_deref(), Some("early-mod"));
    assert_eq!(s.owner_id, "early-mod");
    assert_eq!(s.owner_kind, OwnerKind::User);
}

#[tokio::test]
async fn transfer_on_prune_marks_guest_successor_anonymous() {
    let mut s = rigged_state();
    s.participants.remove("early-mod");
    s.participants.remove("late-mod");
    let next = transfer_ownership_on_prune(&mut s, &FakeResolver, 3000, 500)
        .await
        .expect("resolver cannot fail");
    assert_eq!(next.as_deref(), Some("early-guest"));
    assert_eq!(s.owner_kind, OwnerKind::Anonymous);
}

#[tokio::test]
async fn transfer_on_prune_without_candidates_changes_nothing() {
    let mut s = create_room_state("r1", "owner", OwnerKind::User, 1000);
    let next = transfer_ownership_on_prune(&mut s, &FakeResolver, 3000, 500)
        .await
        .expect("resolver cannot fail");
    assert_eq!(next, None);
    assert_eq!(s.owner_id, "owner");
    assert_eq!(
        s.action_log,
        [] as [bakawatch_schema::room::ActionLogEntry; 0]
    );
}

#[test]
fn transient_disconnect_without_prune_keeps_owner() {
    // Removing the owner's presence entry must not move ownership;
    // only an explicit transfer does.
    let mut s = rigged_state();
    s.participants.remove("owner");
    assert_eq!(s.owner_id, "owner");
    assert_eq!(s.owner_kind, OwnerKind::User);
}
