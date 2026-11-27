use std::collections::BTreeSet;

use bakawatch_realtime::room::actionlog::*;
use bakawatch_realtime::room::ownership::{OWNERSHIP_TRANSFERRED_ACTION, transfer_ownership};
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::action_detail::{
    ActionLogDetail, OwnershipTransferredDetail, PlaybackSeekDetail, PlaylistItemTitleDetail,
    PlaylistResolveDetail, ResolveStatus, StoredActionLogDetail, TransferReason,
};
use bakawatch_schema::room::{
    ActionLogEntry, ActionLogSnapshotEntry, Participant, Role, RoomState, create_room_state,
};
use serde_json::{Value, json};

fn rigged_state() -> RoomState {
    let mut s = create_room_state("room-9", "owner-0", OwnerKind::User, 1000);
    let mut mod_p = Participant::new(Role::Moderator, from_unix_millis(10));
    mod_p.username = Some("mod-name".to_owned());
    s.participants.insert("mod-1".to_owned(), mod_p);
    s
}

#[test]
fn bound_enforced_at_configured_limit() {
    let mut s = rigged_state();
    let limit = action_log_limit(500);
    for i in 0..505 {
        append_with_limit(
            &mut s,
            ActionLogEntry::new(&format!("e{i}"), None, from_unix_millis(i)),
            500,
        );
    }
    assert_eq!(s.action_log.len(), limit);
    assert_eq!(s.action_log.first().expect("first").action, "e5");
    assert_eq!(s.action_log.last().expect("last").action, "e504");
}

#[test]
fn limit_edge_cases_one_and_thousand() {
    assert_eq!(action_log_limit(1), 1);
    assert_eq!(action_log_limit(1000), 1000);
    // Out-of-range inputs clamp to the config range instead of
    // emptying the log or growing it without bound.
    assert_eq!(action_log_limit(0), 1);
    assert_eq!(action_log_limit(9999), 1000);

    let mut s = rigged_state();
    for i in 0..3 {
        append_with_limit(
            &mut s,
            ActionLogEntry::new(&format!("e{i}"), None, from_unix_millis(i)),
            1,
        );
    }
    assert_eq!(s.action_log.len(), 1);
    assert_eq!(s.action_log[0].action, "e2");
}

#[test]
fn newest_first_ordering() {
    let mut s = rigged_state();
    for i in 0..3 {
        append_with_limit(
            &mut s,
            ActionLogEntry::new(&format!("e{i}"), None, from_unix_millis(i)),
            500,
        );
    }
    let newest: Vec<&str> = s
        .persisted_action_log()
        .iter()
        .map(|e| e.action.as_str())
        .collect();
    assert_eq!(newest, vec!["e2", "e1", "e0"]);

    let snap = Vec::<ActionLogSnapshotEntry>::from(&s);
    let actions: Vec<&str> = snap.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(actions, vec!["e2", "e1", "e0"]);
    assert!(snap.iter().all(|e| e.room_id == "room-9"));
}

#[test]
fn transfer_entry_carries_old_new_and_reason() {
    for reason in [
        TransferReason::Prune,
        TransferReason::Cleanup,
        TransferReason::JoinMissing,
    ] {
        let mut s = rigged_state();
        transfer_ownership(&mut s, "mod-1", OwnerKind::User, reason, 2000, 500);
        let entry = s.action_log.last().expect("transfer entry");
        assert_eq!(entry.action, OWNERSHIP_TRANSFERRED_ACTION);
        assert_eq!(
            entry.detail,
            Some(StoredActionLogDetail::Known(
                ActionLogDetail::OwnershipTransferred(OwnershipTransferredDetail {
                    previous_owner_id: "owner-0".to_owned(),
                    new_owner_id: "mod-1".to_owned(),
                    reason: Some(reason),
                })
            ))
        );
        assert_eq!(entry.action, "ownership.transferred");

        // Snapshot projection keeps ids, reason, actor, and username.
        let snap = Vec::<ActionLogSnapshotEntry>::from(&s);
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].actor_user_id.as_deref(), Some("mod-1"));
        assert_eq!(snap[0].actor_username.as_deref(), Some("mod-name"));
        assert_eq!(snap[0].payload, entry.detail);
    }
}

#[test]
fn snapshot_payload_is_the_typed_detail() {
    let mut s = rigged_state();
    let entry = ActionLogEntry::with_detail(
        ActionLogDetail::PlaylistItemTitle(PlaylistItemTitleDetail {
            item_id: "item-1".to_owned(),
            title: "A better title".to_owned(),
        }),
        Some("mod-1"),
        from_unix_millis(1),
    );
    s.action_log.push(entry);
    let snap = ActionLogSnapshotEntry::of(&s, s.action_log.last().expect("entry"));
    assert_eq!(snap.action, "playlist.item_title");
    assert_eq!(
        snap.payload,
        Some(StoredActionLogDetail::Known(
            ActionLogDetail::PlaylistItemTitle(PlaylistItemTitleDetail {
                item_id: "item-1".to_owned(),
                title: "A better title".to_owned(),
            })
        ))
    );
    let value = serde_json::to_value(&snap).expect("serialize snapshot entry");
    assert_eq!(value["payload"]["itemId"], json!("item-1"));
    assert_eq!(value["payload"]["title"], json!("A better title"));
    assert!(
        value.get("error").is_none(),
        "the snapshot no longer lifts an error field"
    );
}

#[test]
fn unknown_action_keeps_its_raw_payload() {
    let mut s = rigged_state();
    s.action_log.push(ActionLogEntry {
        action: "playlist.select".to_owned(),
        actor_id: None,
        at: from_unix_millis(1),
        detail: Some(StoredActionLogDetail::Unstructured(json!({"index": 2}))),
    });
    let snap = ActionLogSnapshotEntry::of(&s, s.action_log.last().expect("entry"));
    let value = serde_json::to_value(&snap).expect("serialize snapshot entry");
    assert_eq!(value["payload"], json!({"index": 2}));
    assert!(
        value["payload"].get("value").is_none(),
        "no non-object lifting wrapper"
    );
}

/// The pre-change fixture as stored entries.
fn legacy_entries() -> Vec<ActionLogEntry> {
    let raw = include_str!("../../fixtures/action_log_legacy.json");
    serde_json::from_str(raw).expect("legacy entries decode")
}

#[test]
fn legacy_fixture_loads_and_round_trips() {
    let raw = include_str!("../../fixtures/action_log_legacy.json");
    let original: Value = serde_json::from_str(raw).expect("fixture is JSON");
    let entries = legacy_entries();
    assert_eq!(entries.len(), 33);

    // Value-for-value round trip: typed variants normalize to the same
    // objects the old writer produced, and every opaque detail is kept
    // exactly as stored.
    assert_eq!(
        serde_json::to_value(&entries).expect("re-serialize"),
        original
    );

    // Every recorded action decoded into its typed variant, the variant
    // names the action it was decoded from, and decoding the re-serialized
    // detail again lands on the same variant. The fixture covers every action
    // code this server records (21 distinct codes, with repeats for the
    // optional-field cases).
    let mut known_actions = BTreeSet::new();
    for entry in &entries {
        if let Some(StoredActionLogDetail::Known(detail)) = &entry.detail {
            assert_eq!(entry.action, detail.action());
            known_actions.insert(entry.action.as_str());
            let wire = serde_json::to_value(detail).expect("detail serializes");
            assert_eq!(
                StoredActionLogDetail::decode(&entry.action, wire),
                *entry.detail.as_ref().expect("detail")
            );
        }
    }
    assert_eq!(known_actions.len(), 21, "fixture covers every action code");
}

#[test]
fn legacy_fixture_keeps_old_and_future_shapes() {
    let entries = legacy_entries();
    assert_eq!(
        entries[0].detail,
        Some(StoredActionLogDetail::Known(
            ActionLogDetail::OwnershipTransferred(OwnershipTransferredDetail {
                previous_owner_id: "owner-0".to_owned(),
                new_owner_id: "mod-1".to_owned(),
                reason: None,
            })
        ))
    );
    assert_eq!(
        entries[6].detail,
        Some(StoredActionLogDetail::Known(ActionLogDetail::PlaybackSeek(
            PlaybackSeekDetail {
                from_ms: 0,
                to_ms: 60_000,
            }
        )))
    );
    assert!(
        matches!(
            entries[28].detail,
            Some(StoredActionLogDetail::Unstructured(_))
        ),
        "a removed action keeps its raw detail"
    );
    assert_eq!(
        entries[30].detail,
        Some(StoredActionLogDetail::Unstructured(
            json!({"itemId": "item-9", "reason": "future-field"})
        )),
        "a known action with an unknown field is kept verbatim"
    );
    assert_eq!(
        entries[31].detail,
        Some(StoredActionLogDetail::Unstructured(Value::String(
            "a bare string from an older writer".to_owned()
        )))
    );
    assert_eq!(entries[32].action, "room.delete");
    assert_eq!(entries[32].detail, None);
}

#[test]
fn legacy_fixture_snapshot_carries_the_payloads() {
    let mut s = rigged_state();
    s.action_log = legacy_entries();
    let snap = Vec::<ActionLogSnapshotEntry>::from(&s);
    let payloads: Vec<_> = snap.iter().map(|entry| entry.payload.clone()).collect();
    assert_eq!(
        payloads,
        s.action_log
            .iter()
            .rev()
            .map(|entry| entry.detail.clone())
            .collect::<Vec<_>>()
    );
    let snapshot_json = serde_json::to_value(&snap).expect("serialize snapshot");
    assert!(
        !snapshot_json.to_string().contains("\"value\""),
        "no {{value: detail}} wrapper"
    );
    let back: Vec<ActionLogSnapshotEntry> =
        serde_json::from_value(snapshot_json).expect("snapshot entries decode");
    assert_eq!(back, snap);
}

#[test]
fn known_action_with_malformed_detail_stays_raw() {
    let detail = json!({"itemId": "item-1", "status": "sideways"});
    let decoded = StoredActionLogDetail::decode("playlist.resolve", detail.clone());
    assert_eq!(decoded, StoredActionLogDetail::Unstructured(detail));

    let no_status = json!({"itemId": "item-1"});
    assert_eq!(
        StoredActionLogDetail::decode("playlist.resolve", no_status.clone()),
        StoredActionLogDetail::Unstructured(no_status),
        "a required field is missing"
    );

    assert_eq!(
        StoredActionLogDetail::decode(
            "playlist.resolve",
            json!({"itemId": "item-1", "status": "ready"})
        ),
        StoredActionLogDetail::Known(ActionLogDetail::PlaylistResolve(PlaylistResolveDetail {
            item_id: "item-1".to_owned(),
            status: ResolveStatus::Ready,
            error: None,
            local_media_id: None,
        }))
    );
}

#[test]
fn snapshot_json_round_trip_is_camel_case() {
    let mut s = rigged_state();
    transfer_ownership(
        &mut s,
        "mod-1",
        OwnerKind::User,
        TransferReason::Prune,
        2000,
        500,
    );
    let snap = Vec::<ActionLogSnapshotEntry>::from(&s);
    let json = serde_json::to_string(&snap).expect("serialize snapshot log");
    for name in [
        "roomId",
        "actorUserId",
        "actorUsername",
        "action",
        "payload",
        "at",
    ] {
        assert!(json.contains(&format!("\"{name}\"")), "missing {name}");
    }
    assert!(!json.contains("room_id"), "snake_case leaked");
    assert!(!json.contains("actor_user_id"), "snake_case leaked");
    let back: Vec<ActionLogSnapshotEntry> =
        serde_json::from_str(&json).expect("deserialize snapshot log");
    assert_eq!(back, snap);

    // Optional fields omit cleanly: an entry without payload has no actor and
    // no payload key.
    let anon = ActionLogSnapshotEntry {
        at: from_unix_millis(1),
        room_id: "r".to_owned(),
        actor_user_id: None,
        actor_username: None,
        action: "e".to_owned(),
        payload: None,
    };
    let anon_json = serde_json::to_string(&anon).expect("serialize");
    assert!(!anon_json.contains("actorUserId"));
    assert!(!anon_json.contains("actorUsername"));
    assert!(!anon_json.contains("payload"));
    let anon_back: ActionLogSnapshotEntry = serde_json::from_str(&anon_json).expect("deserialize");
    assert_eq!(anon_back, anon);
}
