//! Participant departure: when a user's last socket leaves a room, their
//! participant row goes and the room gets a `presence:batch` at once.
//!
//! The durable role stays in the SQL half, so a rejoin restores it; only
//! the ephemeral participant entry (presence, clocks, name) is dropped.

use std::convert::Infallible;

use super::RoomHub;
use super::rooms::Departure;
use crate::dispatch::presence_batch_event;
use crate::dispatch::s2c::presence_entries;
use crate::room::state::{now_ms, remove_participant};
use bakawatch_schema::shared::FanoutEvent;

impl RoomHub {
    /// Remove each departed user's participant row and fan out the room's
    /// `presence:batch` without waiting for the ticker cadence. Rooms that
    /// are gone, or that no longer hold the row, are skipped.
    pub async fn note_participants_left(&self, departed: &[Departure]) {
        let now = now_ms();
        for (room, user) in departed {
            let outcome = self
                .backend
                .update_room(room, |state| {
                    Ok::<bool, Infallible>(remove_participant(state, user, now).is_some())
                })
                .await;
            if let Ok((state, true)) = outcome {
                self.fanout().publish(FanoutEvent::room(
                    room,
                    presence_batch_event(room, presence_entries(&state)),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::state::add_participant;
    use bakawatch_schema::room::{OwnerKind, Participant, Role, create_room_state};
    use std::time::Duration;

    #[tokio::test]
    async fn departure_drops_the_row_keeps_owner_and_announces_the_batch() {
        let room = "departure-1";
        let hub = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
        let mut record = create_room_state(room, "owner-1", OwnerKind::User, 1_700_000_000_000);
        add_participant(&mut record, "owner-1", Participant::new(Role::Owner, 10), 1);
        add_participant(&mut record, "guest-1", Participant::new(Role::Guest, 20), 2);
        hub.backend()
            .store()
            .live
            .put_state(&record)
            .await
            .expect("seed");
        let mut rx = hub.subscribe();

        hub.note_participants_left(&[(room.to_owned(), "guest-1".to_owned())])
            .await;

        let stored = hub
            .backend()
            .store()
            .live
            .get_state(room)
            .await
            .expect("read")
            .expect("room");
        assert!(!stored.participants.contains_key("guest-1"));
        assert!(stored.participants.contains_key("owner-1"));
        assert_eq!(stored.owner_id, "owner-1");

        let mut batch = None;
        for _ in 0..10 {
            match tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
                Ok(Ok(event)) if event.value["type"] == "presence:batch" => {
                    batch = Some(event.value);
                    break;
                }
                _ => {}
            }
        }
        let batch = batch.expect("presence:batch after departure");
        let ids: Vec<&str> = batch["payload"]["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .filter_map(|entry| entry["userId"].as_str())
            .collect();
        assert_eq!(ids, ["owner-1"]);
    }

    #[tokio::test]
    async fn departure_of_an_unknown_room_or_row_is_a_no_op() {
        let hub = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
        hub.note_participants_left(&[("departure-missing".to_owned(), "nobody".to_owned())])
            .await;
        assert!(
            hub.backend()
                .store()
                .live
                .get_state("departure-missing")
                .await
                .expect("read")
                .is_none()
        );
    }
}
