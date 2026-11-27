use bakawatch_realtime::identity::hash_secret;
use bakawatch_realtime::playlist::rest::auth::{AuthDeny, authorize_playlist_mutation};
use bakawatch_realtime::playlist::rest::mutation::{FollowUp, head_follow_up};
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::Role;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, PlaylistItem};

fn state_with_roles() -> RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 1);
    state.participants.insert(
        "mod-1".to_owned(),
        Participant::new(Role::Moderator, from_unix_millis(1)),
    );
    state.participants.insert(
        "guest-1".to_owned(),
        Participant::new(Role::Guest, from_unix_millis(1)),
    );
    state
}

/// Live store with the room and the identity hashes the cases below use.
async fn fake() -> bakawatch_store::Store {
    let live = bakawatch_store::test_helpers::live_store().await;
    live.live
        .put_state(&state_with_roles())
        .await
        .expect("seed room");
    for (user, secret) in [
        ("owner-1", "s-owner"),
        ("mod-1", "s-mod"),
        ("guest-1", "s-guest"),
        ("stranger", "s-stranger"),
    ] {
        live.live
            .set_identity_hash("room-1", user, &hash_secret(secret).unwrap())
            .await
            .expect("seed identity");
    }
    live
}

async fn decide(
    store: &bakawatch_store::Store,
    state: &RoomState,
    user_id: Option<&str>,
    user_secret: Option<&str>,
) -> Result<Role, AuthDeny> {
    authorize_playlist_mutation(store, async { Ok(None) }, state, user_id, user_secret)
        .await
        .map(|access| access.role)
}

fn denied(result: &Result<Role, AuthDeny>) -> bool {
    matches!(result, Err(AuthDeny::Unauthorized(_)))
}

#[tokio::test]
async fn anonymous_owner_and_moderator_are_allowed() {
    let rooms = fake().await;
    let state = rooms.live.get_state("room-1").await.unwrap().unwrap();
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
    let rooms = fake().await;
    let state = rooms.live.get_state("room-1").await.unwrap().unwrap();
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
    let rooms = fake().await;
    let state = rooms.live.get_state("room-1").await.unwrap().unwrap();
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
    use bakawatch_realtime::dispatch::join::SessionKind;
    use bakawatch_schema::room::rules::gate::can_mutate;

    // The helper decides through the shared gate function, not a copy:
    // whatever `can_mutate` says for the derived role is the answer.
    let rooms = fake().await;
    let state = rooms.live.get_state("room-1").await.unwrap().unwrap();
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

fn lazy_item(id: &str, name: &str, url: &str) -> PlaylistItem {
    PlaylistItem {
        id: id.to_owned(),
        name: name.to_owned(),
        source_url: url.to_owned(),
        ingest_status: "resolving".to_owned(),
        ..PlaylistItem::default()
    }
}

#[test]
fn head_follow_up_resolves_a_lazy_queue_head() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 1);
    // Nothing queued: an import resolves nothing.
    assert_eq!(head_follow_up(&state), None);

    state.playlist.push(lazy_item(
        "item-1",
        "Episode 1",
        "https://cdn.example/web/#/details?id=abc",
    ));
    state.playlist.push(lazy_item(
        "item-2",
        "",
        "https://cdn.example/web/#/details?id=def",
    ));
    // Only the head: the entries behind it wait for the queue to reach them.
    assert_eq!(
        head_follow_up(&state),
        Some(FollowUp {
            item_id: "item-1".to_owned(),
            url: "https://cdn.example/web/#/details?id=abc".to_owned(),
            name: Some("Episode 1".to_owned()),
        })
    );

    // A head already ready (or failed) has nothing to resolve.
    state.playlist[0].ingest_status = "ready".to_owned();
    assert_eq!(head_follow_up(&state), None);
    state.playlist[0].ingest_status = "error".to_owned();
    assert_eq!(head_follow_up(&state), None);

    // A local file waits for its provider, not the resolver.
    state.playlist[0].ingest_status = "resolving".to_owned();
    state.playlist[0].source_url = String::new();
    assert_eq!(head_follow_up(&state), None);
}
