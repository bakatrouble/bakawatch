use bakawatch_realtime::room::actionlog::*;
use bakawatch_realtime::room::ownership::OWNERSHIP_TRANSFERRED_ACTION;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::ActionLogEntry;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{
    ActionLogSnapshotEntry, action_log_newest_first, persisted_newest_first, snapshot_entry,
};
use bakawatch_schema::room::{OwnerKind, Participant, Role};
use serde_json::Value;
use serde_json::json;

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
    let newest: Vec<&str> = persisted_newest_first(&s)
        .iter()
        .map(|e| e.action.as_str())
        .collect();
    assert_eq!(newest, vec!["e2", "e1", "e0"]);

    let snap = action_log_newest_first(&s);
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
        record_ownership_transfer(&mut s, "owner-0", "mod-1", reason, 2000, 500);
        let entry = s.action_log.last().expect("transfer entry");
        assert_eq!(entry.action, OWNERSHIP_TRANSFERRED_ACTION);
        let detail = entry.detail.as_ref().expect("detail");
        assert_eq!(detail["previousOwnerId"], json!("owner-0"));
        assert_eq!(detail["newOwnerId"], json!("mod-1"));
        assert_eq!(detail["reason"], json!(reason.as_str()));

        // Snapshot projection keeps ids, reason, actor, and username.
        let snap = action_log_newest_first(&s);
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].actor_user_id.as_deref(), Some("mod-1"));
        assert_eq!(snap[0].actor_username.as_deref(), Some("mod-name"));
        assert_eq!(snap[0].payload["reason"], json!(reason.as_str()));
        assert_eq!(snap[0].payload["previousOwnerId"], json!("owner-0"));
        assert_eq!(snap[0].payload["newOwnerId"], json!("mod-1"));
    }
}

#[test]
fn snapshot_error_lifts_only_string_errors() {
    let mut s = rigged_state();
    // String error lifts out; the payload keeps the full object.
    s.action_log.push(ActionLogEntry {
        action: "e-str".to_owned(),
        actor_id: None,
        at: from_unix_millis(1),
        detail: Some(json!({"error": "boom", "code": 7})),
    });
    let snap = snapshot_entry(&s, s.action_log.last().expect("entry"));
    assert_eq!(snap.error.as_deref(), Some("boom"));
    assert_eq!(snap.payload["error"], json!("boom"));
    assert_eq!(snap.payload["code"], json!(7));
}

#[test]
fn snapshot_error_malformed_is_none() {
    let mut s = rigged_state();
    // Non-string errors degrade to None (previous `as_str` behaviour).
    for (name, detail) in [
        ("number", json!({"error": 42})),
        ("object", json!({"error": {"code": 1}})),
        ("array", json!({"error": ["boom"]})),
        ("bool", json!({"error": true})),
        ("null", json!({"error": null})),
        ("missing", json!({"code": 7})),
    ] {
        s.action_log.push(ActionLogEntry {
            action: format!("e-{name}"),
            actor_id: None,
            at: from_unix_millis(1),
            detail: Some(detail),
        });
        let snap = snapshot_entry(&s, s.action_log.last().expect("entry"));
        assert_eq!(snap.error, None, "malformed error {name} must be None");
        s.action_log.pop();
    }
    // Non-object details never carry an error.
    for (name, detail) in [
        ("string", Value::String("boom".to_owned())),
        ("number", json!(42)),
        ("array", json!(["boom"])),
    ] {
        s.action_log.push(ActionLogEntry {
            action: format!("e-{name}"),
            actor_id: None,
            at: from_unix_millis(1),
            detail: Some(detail),
        });
        let snap = snapshot_entry(&s, s.action_log.last().expect("entry"));
        assert_eq!(snap.error, None, "non-object detail {name} has no error");
        s.action_log.pop();
    }
}
#[test]
fn snapshot_json_round_trip_is_camel_case() {
    let mut s = rigged_state();
    record_ownership_transfer(&mut s, "owner-0", "mod-1", TransferReason::Prune, 2000, 500);
    let snap = action_log_newest_first(&s);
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

    // Optional fields omit cleanly: anonymous entry has no actor/error.
    let anon = ActionLogSnapshotEntry {
        at: from_unix_millis(1),
        room_id: "r".to_owned(),
        actor_user_id: None,
        actor_username: None,
        action: "e".to_owned(),
        payload: json!({}),
        error: None,
    };
    let anon_json = serde_json::to_string(&anon).expect("serialize");
    assert!(!anon_json.contains("actorUserId"));
    assert!(!anon_json.contains("actorUsername"));
    assert!(!anon_json.contains("error"));
    let anon_back: ActionLogSnapshotEntry = serde_json::from_str(&anon_json).expect("deserialize");
    assert_eq!(anon_back, anon);
}
