use bakawatch_schema::room::Role;
use bakawatch_schema::ws::client::signal::SignalBody;
use bakawatch_schema::ws::server::message::*;

#[test]
fn every_variant_reports_its_wire_type() {
    let state = bakawatch_schema::room::create_room_state(
        "room-1",
        "owner-1",
        bakawatch_schema::room::OwnerKind::User,
        100,
    );
    let messages = [
        ServerMessage::room_snapshot(&state, false, false),
        ServerMessage::room_control_structure(&state),
        ServerMessage::room_control_playback(&state, 101),
        ServerMessage::room_deleted("room-1"),
        ServerMessage::room_kicked("room-1"),
        ServerMessage::join_rejected("slug_taken", Some("room-1")),
        ServerMessage::admission_changed(&state),
        ServerMessage::capabilities("room-1", "u1", Role::Guest, None),
        ServerMessage::session_clock(1_700_000_000_000, 42),
        ServerMessage::presence_batch("room-1", Vec::new()),
        ServerMessage::room_error("invalid_payload", None),
        ServerMessage::room_error_with_reason("resolve_failed", "boom"),
        ServerMessage::preview_result("p1".to_owned(), false, 0, Vec::new()),
        ServerMessage::local_media_read("room-1", "q1", "owner-1", "m1", 0, 99),
        ServerMessage::local_media_signal_receive(
            "room-1",
            "u1",
            "m1",
            SignalBody {
                signal_type: bakawatch_schema::ws::SignalType::Offer,
                sdp: Some("v=0".to_owned()),
                candidate: None,
                sdp_mid: None,
                sdp_mline_index: None,
            },
        ),
    ];
    let expected = [
        "room:snapshot",
        "room:control",
        "room:control",
        "room:deleted",
        "room:kicked",
        "room:join:rejected",
        "room:admission:changed",
        "session:capabilities",
        "session:clock",
        "presence:batch",
        "room:error",
        "room:error",
        "playlist:preview:result",
        "local-media:read",
        "local-media:webrtc:signal",
    ];
    assert_eq!(messages.len(), expected.len());
    for (message, want) in messages.into_iter().zip(expected) {
        assert_eq!(message.message_type(), want);
        let value = message.into_value();
        assert_eq!(value["type"], want, "wire type for {want}");
    }
}

#[test]
fn room_id_accessor_matches_envelope() {
    let state = bakawatch_schema::room::create_room_state(
        "room-9",
        "owner-1",
        bakawatch_schema::room::OwnerKind::User,
        100,
    );
    assert_eq!(
        ServerMessage::room_snapshot(&state, false, false).room_id(),
        Some("room-9")
    );
    assert_eq!(
        ServerMessage::room_deleted("room-9").room_id(),
        Some("room-9")
    );
    assert_eq!(
        ServerMessage::join_rejected("slug_taken", None).room_id(),
        None
    );
    assert_eq!(ServerMessage::session_clock(1, 2).room_id(), None);
    assert_eq!(ServerMessage::room_error("internal", None).room_id(), None);
}

/// Structure frames sent out of order still carry their revisions, so a
/// client can order them; the room instance (`instanceId`) is the same for
/// every frame of one record.
#[test]
fn structure_frames_carry_revisions_and_room_instance() {
    let mut state = bakawatch_schema::room::create_room_state(
        "room-3",
        "owner-1",
        bakawatch_schema::room::OwnerKind::User,
        100,
    );
    state.instance_id = uuid::Uuid::from_u128(3);
    let mut frames = Vec::new();
    for revision in [1_u64, 2, 3] {
        state.revision = revision;
        frames.push(ServerMessage::room_control_structure(&state).into_value());
    }
    // Delivered newest first, then older ones: the revisions order them.
    let delivered: Vec<u64> = [2_usize, 1, 0]
        .into_iter()
        .map(|i| frames[i]["payload"]["state"]["revision"].as_u64().unwrap())
        .collect();
    assert_eq!(delivered, vec![3, 2, 1]);
    for frame in &frames {
        assert_eq!(
            frame["payload"]["state"]["instanceId"],
            uuid::Uuid::from_u128(3).to_string()
        );
    }
    let playback = ServerMessage::room_control_playback(&state, 150).into_value();
    assert_eq!(
        playback["payload"]["instanceId"],
        uuid::Uuid::from_u128(3).to_string()
    );
}

/// A recreated room under the same slug starts at revision 0 with a new
/// `instanceId`; the frame identifies it as another instance.
#[test]
fn recreated_room_frame_carries_a_new_instance_id() {
    let mut old_live = bakawatch_schema::room::create_room_state(
        "room-4",
        "owner-1",
        bakawatch_schema::room::OwnerKind::User,
        100,
    );
    old_live.revision = 9;
    old_live.instance_id = uuid::Uuid::from_u128(0x01d);
    let mut recreated = bakawatch_schema::room::create_room_state(
        "room-4",
        "owner-1",
        bakawatch_schema::room::OwnerKind::User,
        500,
    );
    recreated.instance_id = uuid::Uuid::from_u128(0x0e0);
    let old_frame = ServerMessage::room_control_structure(&old_live).into_value();
    let new_frame = ServerMessage::room_control_structure(&recreated).into_value();
    assert_eq!(old_frame["payload"]["state"]["revision"], 9);
    assert_eq!(new_frame["payload"]["state"]["revision"], 0);
    assert_eq!(
        old_frame["payload"]["state"]["instanceId"],
        uuid::Uuid::from_u128(0x01d).to_string()
    );
    assert_eq!(
        new_frame["payload"]["state"]["instanceId"],
        uuid::Uuid::from_u128(0x0e0).to_string()
    );
}
