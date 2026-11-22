use crate::identity::hash_secret;
use crate::playlist_rest::PlaylistAuthStore;
use crate::playlist_rest::{AuthDeny, authorize_playlist_mutation};
use bakasync_domain::state::Role;
use bakasync_domain::state::RoomState;
use bakasync_domain::state::{OwnerKind, Participant, create_room_state};
use std::collections::HashMap;

#[derive(Default)]
struct Fake {
    states: HashMap<String, RoomState>,
    identities: HashMap<(String, String), String>,
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl PlaylistAuthStore for Fake {
    type Error = String;

    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, String> {
        Ok(self.states.get(room_id).cloned())
    }

    async fn identity_matches(
        &self,
        room_id: &str,
        user_id: &str,
        secret: &str,
    ) -> Result<bool, String> {
        Ok(self
            .identities
            .get(&(room_id.to_owned(), user_id.to_owned()))
            .is_some_and(|hash| crate::identity::verify_secret(secret, hash)))
    }
}

fn state_with_roles() -> RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 1);
    state
        .participants
        .insert("mod-1".to_owned(), Participant::new(Role::Moderator, 1));
    state
        .participants
        .insert("guest-1".to_owned(), Participant::new(Role::Guest, 1));
    state
}

fn fake() -> Fake {
    let state = state_with_roles();
    let mut rooms = Fake::default();
    rooms.identities.insert(
        ("room-1".to_owned(), "owner-1".to_owned()),
        hash_secret("s-owner").unwrap(),
    );
    rooms.identities.insert(
        ("room-1".to_owned(), "mod-1".to_owned()),
        hash_secret("s-mod").unwrap(),
    );
    rooms.identities.insert(
        ("room-1".to_owned(), "guest-1".to_owned()),
        hash_secret("s-guest").unwrap(),
    );
    rooms.identities.insert(
        ("room-1".to_owned(), "stranger".to_owned()),
        hash_secret("s-stranger").unwrap(),
    );
    rooms.states.insert("room-1".to_owned(), state);
    rooms
}

async fn decide(
    rooms: &Fake,
    state: &RoomState,
    user_id: Option<&str>,
    user_secret: Option<&str>,
) -> Result<Role, AuthDeny> {
    authorize_playlist_mutation(rooms, async { Ok(None) }, state, user_id, user_secret)
        .await
        .map(|access| access.role)
}

fn denied(result: &Result<Role, AuthDeny>) -> bool {
    matches!(result, Err(AuthDeny::Unauthorized(_)))
}

#[tokio::test]
async fn anonymous_owner_and_moderator_are_allowed() {
    let rooms = fake();
    let state = rooms.load_state("room-1").await.unwrap().unwrap();
    assert_eq!(
        decide(&rooms, &state, Some("owner-1"), Some("s-owner")).await,
        Ok(Role::Owner)
    );
    assert_eq!(
        decide(&rooms, &state, Some("mod-1"), Some("s-mod")).await,
        Ok(Role::Moderator)
    );
}

#[tokio::test]
async fn anonymous_guest_and_stranger_are_denied() {
    let rooms = fake();
    let state = rooms.load_state("room-1").await.unwrap().unwrap();
    // Stored guest participant: role denies.
    assert!(denied(
        &decide(&rooms, &state, Some("guest-1"), Some("s-guest")).await
    ));
    // Verified identity but no participant row: default join role
    // (guest) denies.
    assert!(denied(
        &decide(&rooms, &state, Some("stranger"), Some("s-stranger")).await
    ));
}

#[tokio::test]
async fn wrong_secret_and_missing_pair_are_denied() {
    let rooms = fake();
    let state = rooms.load_state("room-1").await.unwrap().unwrap();
    assert!(denied(
        &decide(&rooms, &state, Some("mod-1"), Some("wrong")).await
    ));
    assert!(denied(&decide(&rooms, &state, None, None).await));
    assert!(denied(
        &decide(&rooms, &state, Some("mod-1"), Some("")).await
    ));
    assert!(denied(
        &decide(&rooms, &state, Some("  "), Some("s-mod")).await
    ));
}

#[tokio::test]
async fn denials_carry_the_shared_gate_rule() {
    use crate::dispatch::join::SessionKind;
    use crate::gate::can_mutate;

    // The helper decides through the shared gate function, not a copy:
    // whatever `can_mutate` says for the derived role is the answer.
    let rooms = fake();
    let state = rooms.load_state("room-1").await.unwrap().unwrap();
    for (user, secret, role) in [
        ("owner-1", "s-owner", Role::Owner),
        ("mod-1", "s-mod", Role::Moderator),
    ] {
        let access = authorize_playlist_mutation(
            &rooms,
            async { Ok(None) },
            &state,
            Some(user),
            Some(secret),
        )
        .await
        .expect("mutator allowed");
        assert_eq!(access.role, role);
        assert!(can_mutate(SessionKind::Room, access.role));
    }
    let deny = authorize_playlist_mutation(&rooms, async { Ok(None) }, &state, None, None)
        .await
        .expect_err("missing pair must be denied");
    assert!(matches!(deny, AuthDeny::Unauthorized(_)));
}
