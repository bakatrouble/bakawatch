use serde_json::json;

use super::*;
use crate::realtime::state::{OwnerKind, Participant, Role, add_participant, create_room_state};

fn room() -> RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    add_participant(
        &mut state,
        "owner-1",
        Participant::new(Role::Owner, 100),
        100,
    );
    state.playlist.push(crate::realtime::state::PlaylistItem {
        id: "item-1".to_owned(),
        ..Default::default()
    });
    state
}

#[test]
fn presence_patch_updates_only_provided_fields() {
    let mut state = room();
    apply_participant_update(&mut state, "owner-1", &json!({"paused": true}), 200).unwrap();
    let presence = &state.participants["owner-1"].presence;
    assert!(presence.paused);
    assert!(!presence.loading);
    assert_eq!(presence.updated_at, 200);
    apply_participant_update(
        &mut state,
        "owner-1",
        &json!({"currentTimeMs": 12.5, "error": "boom"}),
        300,
    )
    .unwrap();
    let presence = &state.participants["owner-1"].presence;
    assert!(presence.paused, "unmentioned fields persist");
    assert_eq!(presence.current_time_ms, 12.5);
    assert_eq!(presence.error.as_deref(), Some("boom"));
    apply_participant_update(&mut state, "owner-1", &json!({"error": null}), 400).unwrap();
    assert_eq!(state.participants["owner-1"].presence.error, None);
}

#[test]
fn presence_rejects_bad_numbers_and_strangers() {
    let mut state = room();
    for payload in [
        json!({"currentTimeMs": -1.0}),
        json!({"paused": "yes"}),
        json!({"error": 42}),
    ] {
        assert_eq!(
            apply_participant_update(&mut state, "owner-1", &payload, 200),
            Err(PresenceError::InvalidPayload)
        );
    }
    assert_eq!(
        apply_participant_update(&mut state, "ghost", &json!({"paused": true}), 200),
        Err(PresenceError::InvalidPayload)
    );
}

#[test]
fn seek_preview_bounds_and_clear() {
    let mut state = room();
    let anchor = state.playback.timeline_anchor_ms;
    assert_eq!(
        apply_seek_preview(&mut state, "owner-1", &json!({"active": true}), 200),
        Err(PresenceError::InvalidPayload),
        "active without targetMs rejects"
    );
    for payload in [
        json!({"active": true, "targetMs": -1.0}),
        json!({"active": true, "targetMs": MAX_POSITION_MS + 1.0}),
        json!({}),
    ] {
        assert_eq!(
            apply_seek_preview(&mut state, "owner-1", &payload, 200),
            Err(PresenceError::InvalidPayload)
        );
    }
    apply_seek_preview(
        &mut state,
        "owner-1",
        &json!({"active": true, "targetMs": 5000.0}),
        200,
    )
    .unwrap();
    let preview = state.playback.seek_preview.as_ref().expect("set");
    assert_eq!(preview.user_id, "owner-1");
    assert_eq!(preview.target_ms, 5000.0);
    assert_eq!(
        state.playback.timeline_anchor_ms, anchor,
        "anchor never moves"
    );
    apply_seek_preview(&mut state, "owner-1", &json!({"active": false}), 300).unwrap();
    assert_eq!(state.playback.seek_preview, None);
}

#[test]
fn viewer_preferences_bound_oldest_first() {
    let mut state = room();
    for index in 0..=MAX_VIEWER_PREFERENCES {
        state.playlist.push(crate::realtime::state::PlaylistItem {
            id: format!("item-{index}"),
            ..Default::default()
        });
    }
    for (tick, index) in (0..=MAX_VIEWER_PREFERENCES).enumerate() {
        apply_viewer_preferences(
            &mut state,
            "owner-1",
            &json!({"itemId": format!("item-{index}"), "streamId": "s1"}),
            1000 + tick as i64,
        )
        .unwrap();
    }
    let preferences = &state.participants["owner-1"].presence.preferences;
    assert_eq!(preferences.len(), MAX_VIEWER_PREFERENCES);
    assert!(!preferences.contains_key("item-0"), "oldest evicted");
    assert!(preferences.contains_key(&format!("item-{MAX_VIEWER_PREFERENCES}")));
    assert_eq!(
        apply_viewer_preferences(
            &mut state,
            "owner-1",
            &json!({"itemId": "missing", "streamId": "s1"}),
            9999
        ),
        Err(PresenceError::InvalidPayload)
    );
    assert_eq!(
        apply_viewer_preferences(&mut state, "owner-1", &json!({"itemId": "item-1"}), 9999),
        Err(PresenceError::InvalidPayload),
        "neither streamId nor textTrackId rejects"
    );
}
