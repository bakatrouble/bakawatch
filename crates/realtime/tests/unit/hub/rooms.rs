use bakawatch_realtime::hub::rooms::*;

#[tokio::test]
async fn join_leave_and_ticker_guard() {
    let registry = RoomRegistry::default();
    let a = registry.alloc_socket();
    let b = registry.alloc_socket();
    assert_ne!(a, b);

    registry.join("room-1", a, None).await;
    registry.join("room-1", b, None).await;
    assert_eq!(registry.member_count("room-1").await, 2);
    assert!(!registry.is_empty("room-1").await);

    registry.leave_all(a).await;
    assert_eq!(registry.member_count("room-1").await, 1);

    let mut live = registry.live_rooms().await;
    assert_eq!(live, ["room-1".to_owned()].into_iter().collect());
    registry.leave_all(b).await;
    assert!(registry.is_empty("room-1").await);
    live = registry.live_rooms().await;
    assert!(live.is_empty(), "empty rooms are not live");

    assert!(registry.claim_ticker("room-1"));
    assert!(!registry.claim_ticker("room-1"));
    registry.release_ticker("room-1");
    assert!(registry.claim_ticker("room-1"));

    registry.leave_all(b).await;
    assert!(registry.is_empty("room-1").await);
    assert!(registry.is_empty("room-unknown").await);
}

/// Leaving one room keeps the socket in the others; the last member
/// out drops the room entry.
#[tokio::test]
async fn leave_one_room_keeps_other_memberships() {
    let registry = RoomRegistry::default();
    let a = registry.alloc_socket();
    let b = registry.alloc_socket();
    registry.join("old-room", a, None).await;
    registry.join("old-room", b, None).await;
    registry.join("other-room", a, None).await;

    registry.leave("old-room", a).await;
    assert_eq!(registry.member_count("old-room").await, 1);
    assert_eq!(registry.member_count("other-room").await, 1);

    registry.leave("old-room", b).await;
    assert!(registry.is_empty("old-room").await);
    assert_eq!(registry.member_count("other-room").await, 1);
}

/// The last socket of a user out reports the user as departed; a second
/// socket of the same user keeps them in the room; anonymous sockets
/// never report anyone.
#[tokio::test]
async fn leave_all_reports_only_users_without_other_sockets() {
    let registry = RoomRegistry::default();
    let tab_one = registry.alloc_socket();
    let tab_two = registry.alloc_socket();
    let guest = registry.alloc_socket();
    let anon = registry.alloc_socket();
    registry.join("room-1", tab_one, Some("alice")).await;
    registry.join("room-1", tab_two, Some("alice")).await;
    registry.join("room-1", guest, Some("bob")).await;
    registry.join("room-1", anon, None).await;
    registry.join("room-2", guest, Some("bob")).await;

    assert!(
        registry.leave_all(tab_one).await.is_empty(),
        "alice still has tab two"
    );
    assert!(
        registry.leave_all(anon).await.is_empty(),
        "anonymous socket"
    );

    let departed = registry.leave_all(tab_two).await;
    assert_eq!(departed, [("room-1".to_owned(), "alice".to_owned())]);

    let mut departed = registry.leave_all(guest).await;
    departed.sort();
    assert_eq!(
        departed,
        [
            ("room-1".to_owned(), "bob".to_owned()),
            ("room-2".to_owned(), "bob".to_owned()),
        ]
    );
    assert!(registry.live_rooms().await.is_empty());
}
