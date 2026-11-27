//! Presence tests: typed decode through the `ws::schema` structs, then apply.
//!
//! Each case decodes the flat envelope (`type` plus inline fields) into its
//! message struct — a shape violation is `invalid_payload` — and applies it.
//! The last test in each family covers every decode failure of that family.

use bakawatch_schema::instant::from_unix_millis;
use serde_json::{Value, json};

use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::rules::presence::*;
use bakawatch_schema::room::rules::state::add_participant;
use bakawatch_schema::room::{OwnerKind, Participant, Role};
use bakawatch_schema::shared::playback::MAX_POSITION_MS;
use bakawatch_schema::shared::{
    ParticipantUpdateMessage, SeekPreviewMessage, ViewerMediaPreferencesMessage,
};

fn room() -> RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    add_participant(
        &mut state,
        "owner-1",
        Participant::new(Role::Owner, from_unix_millis(100)),
        100,
    );
    state.playlist.push(bakawatch_schema::room::PlaylistItem {
        id: "item-1".to_owned(),
        ..Default::default()
    });
    state
}

/// Decode the flat envelope for `msg_type` through the message struct.
fn decode_participant(fields: Value) -> Result<ParticipantUpdateMessage, PresenceError> {
    let mut envelope = fields;
    envelope.as_object_mut().expect("fields object").insert(
        "type".to_owned(),
        Value::String("participant:update".to_owned()),
    );
    serde_json::from_value(envelope).map_err(|_| PresenceError::InvalidPayload)
}

fn decode_seek(fields: Value) -> Result<SeekPreviewMessage, PresenceError> {
    let mut envelope = fields;
    envelope
        .as_object_mut()
        .expect("fields object")
        .insert("type".to_owned(), Value::String("seek:preview".to_owned()));
    serde_json::from_value(envelope).map_err(|_| PresenceError::InvalidPayload)
}

fn decode_preferences(fields: Value) -> Result<ViewerMediaPreferencesMessage, PresenceError> {
    let mut envelope = fields;
    envelope.as_object_mut().expect("fields object").insert(
        "type".to_owned(),
        Value::String("viewer:media:preferences".to_owned()),
    );
    serde_json::from_value(envelope).map_err(|_| PresenceError::InvalidPayload)
}

#[test]
fn presence_patch_updates_only_provided_fields() {
    let mut state = room();
    let msg = decode_participant(json!({"paused": true})).unwrap();
    apply_participant_update(&mut state, "owner-1", &msg, 200).unwrap();
    let presence = &state.participants["owner-1"].presence;
    assert!(presence.paused);
    assert!(!presence.loading);
    assert_eq!(presence.updated_at, 200);
    let msg = decode_participant(json!({"currentTimeMs": 12.5, "error": "boom"})).unwrap();
    apply_participant_update(&mut state, "owner-1", &msg, 300).unwrap();
    let presence = &state.participants["owner-1"].presence;
    assert!(presence.paused, "unmentioned fields persist");
    assert_eq!(presence.current_time_ms, 12.5);
    assert_eq!(presence.error.as_deref(), Some("boom"));
    let msg = decode_participant(json!({"error": null})).unwrap();
    apply_participant_update(&mut state, "owner-1", &msg, 400).unwrap();
    assert_eq!(state.participants["owner-1"].presence.error, None);
}

#[test]
fn presence_rejects_bad_numbers_and_strangers() {
    let mut state = room();
    for fields in [
        json!({"currentTimeMs": -1.0}),
        json!({"paused": "yes"}),
        json!({"error": 42}),
    ] {
        let result = decode_participant(fields)
            .and_then(|msg| apply_participant_update(&mut state, "owner-1", &msg, 200));
        assert_eq!(result, Err(PresenceError::InvalidPayload));
    }
    let msg = decode_participant(json!({"paused": true})).unwrap();
    assert_eq!(
        apply_participant_update(&mut state, "ghost", &msg, 200),
        Err(PresenceError::InvalidPayload)
    );
}

#[test]
fn presence_typed_decoding_rejects_bad_envelopes() {
    // Valid envelope (every patch field) decodes.
    decode_participant(
        json!({"type": "participant:update", "paused": true, "loading": false, "currentTimeMs": 1.5, "error": null}),
    )
    .expect("valid presence decodes");
    // Each invalid shape nacks `invalid_payload`: wrong types, negative
    // playhead, and an overlong error.
    for bad in [
        json!({"type": "participant:update", "paused": "yes"}),
        json!({"type": "participant:update", "loading": 1}),
        json!({"type": "participant:update", "currentTimeMs": "soon"}),
        json!({"type": "participant:update", "currentTimeMs": -1.0}),
        json!({"type": "participant:update", "error": 42}),
        json!({"type": "participant:update", "error": "x".repeat(MAX_ERROR_LEN + 1)}),
    ] {
        let result = decode_participant(bad.clone())
            .and_then(|msg| apply_participant_update(&mut room(), "owner-1", &msg, 200));
        assert_eq!(result, Err(PresenceError::InvalidPayload), "reject {bad}");
    }
}

#[test]
fn seek_preview_bounds_and_clear() {
    let mut state = room();
    let anchor = state.playback.timeline_anchor_ms;
    let msg = decode_seek(json!({"active": true})).unwrap();
    assert_eq!(
        apply_seek_preview(&mut state, "owner-1", &msg, 200),
        Err(PresenceError::InvalidPayload),
        "active without targetMs rejects"
    );
    for fields in [
        json!({"active": true, "targetMs": -1.0}),
        json!({"active": true, "targetMs": MAX_POSITION_MS + 1.0}),
        json!({}),
    ] {
        let result = decode_seek(fields)
            .and_then(|msg| apply_seek_preview(&mut state, "owner-1", &msg, 200));
        assert_eq!(result, Err(PresenceError::InvalidPayload));
    }
    let msg = decode_seek(json!({"active": true, "targetMs": 5000.0})).unwrap();
    apply_seek_preview(&mut state, "owner-1", &msg, 200).unwrap();
    let preview = state.playback.seek_preview.as_ref().expect("set");
    assert_eq!(preview.user_id, "owner-1");
    assert_eq!(preview.target_ms, 5000.0);
    assert_eq!(
        state.playback.timeline_anchor_ms, anchor,
        "anchor never moves"
    );
    let msg = decode_seek(json!({"active": false})).unwrap();
    apply_seek_preview(&mut state, "owner-1", &msg, 300).unwrap();
    assert_eq!(state.playback.seek_preview, None);
}

#[test]
fn seek_preview_typed_decoding_rejects_bad_envelopes() {
    // Valid envelopes (set and clear) decode.
    decode_seek(json!({"type": "seek:preview", "active": true, "targetMs": 5000.0}))
        .expect("set decodes");
    decode_seek(json!({"type": "seek:preview", "active": false})).expect("clear decodes");
    // Clearing ignores a wrongly typed target.
    decode_seek(json!({"type": "seek:preview", "active": false, "targetMs": "soon"}))
        .expect("clearing ignores targetMs");
    // Every other invalid shape nacks `invalid_payload`.
    for bad in [
        json!({"type": "seek:preview"}),
        json!({"type": "seek:preview", "active": "yes"}),
        json!({"type": "seek:preview", "active": true}),
        json!({"type": "seek:preview", "active": true, "targetMs": -1.0}),
        json!({"type": "seek:preview", "active": true, "targetMs": MAX_POSITION_MS + 1.0}),
        json!({"type": "seek:preview", "active": true, "targetMs": "soon"}),
    ] {
        let result = decode_seek(bad.clone())
            .and_then(|msg| apply_seek_preview(&mut room(), "owner-1", &msg, 200));
        assert_eq!(result, Err(PresenceError::InvalidPayload), "reject {bad}");
    }
}

#[test]
#[allow(
    clippy::cast_possible_wrap,
    reason = "tick bounded by MAX_VIEWER_PREFERENCES; fits i64."
)]
fn viewer_preferences_bound_oldest_first() {
    let mut state = room();
    for index in 0..=MAX_VIEWER_PREFERENCES {
        state.playlist.push(bakawatch_schema::room::PlaylistItem {
            id: format!("item-{index}"),
            ..Default::default()
        });
    }
    for (tick, index) in (0..=MAX_VIEWER_PREFERENCES).enumerate() {
        let msg = decode_preferences(json!({"itemId": format!("item-{index}"), "streamId": "s1"}))
            .unwrap();
        apply_viewer_preferences(&mut state, "owner-1", &msg, 1000 + tick as i64).unwrap();
    }
    let preferences = &state.participants["owner-1"].presence.preferences;
    assert_eq!(preferences.len(), MAX_VIEWER_PREFERENCES);
    assert!(!preferences.contains_key("item-0"), "oldest evicted");
    assert!(preferences.contains_key(&format!("item-{MAX_VIEWER_PREFERENCES}")));
    let msg = decode_preferences(json!({"itemId": "missing", "streamId": "s1"})).unwrap();
    assert_eq!(
        apply_viewer_preferences(&mut state, "owner-1", &msg, 9999),
        Err(PresenceError::InvalidPayload)
    );
    let msg = decode_preferences(json!({"itemId": "item-1"})).unwrap();
    assert_eq!(
        apply_viewer_preferences(&mut state, "owner-1", &msg, 9999),
        Err(PresenceError::InvalidPayload),
        "neither streamId nor textTrackId rejects"
    );
}

#[test]
fn viewer_audio_track_choice_is_stored_per_item_and_clears() {
    let mut state = room();
    let msg = decode_preferences(json!({"itemId": "item-1", "audioTrackId": "2"})).unwrap();
    apply_viewer_preferences(&mut state, "owner-1", &msg, 1000).unwrap();
    let pref = &state.participants["owner-1"].presence.preferences["item-1"];
    assert_eq!(pref.audio_track_id.as_deref(), Some("2"));
    assert_eq!(pref.stream_id, None, "absent keys do not change");

    // A text-track write leaves the audio choice in place.
    let msg = decode_preferences(json!({"itemId": "item-1", "textTrackId": "en-1"})).unwrap();
    apply_viewer_preferences(&mut state, "owner-1", &msg, 1001).unwrap();
    let pref = &state.participants["owner-1"].presence.preferences["item-1"];
    assert_eq!(pref.audio_track_id.as_deref(), Some("2"));

    let msg = decode_preferences(json!({"itemId": "item-1", "audioTrackId": null})).unwrap();
    apply_viewer_preferences(&mut state, "owner-1", &msg, 1002).unwrap();
    let pref = &state.participants["owner-1"].presence.preferences["item-1"];
    assert_eq!(pref.audio_track_id, None);
    assert_eq!(pref.text_track_id.as_deref(), Some("en-1"));
}

#[test]
fn viewer_preferences_typed_decoding_rejects_bad_envelopes() {
    // Valid envelopes (set, clear one key, clear both) decode.
    decode_preferences(
        json!({"type": "viewer:media:preferences", "itemId": "item-1", "streamId": "s1"}),
    )
    .expect("set decodes");
    decode_preferences(
        json!({"type": "viewer:media:preferences", "itemId": "item-1", "streamId": null}),
    )
    .expect("clear decodes");
    // Explicit null clears the key afterwards.
    let mut state = room();
    let msg = decode_preferences(json!({"itemId": "item-1", "streamId": "s1"})).unwrap();
    apply_viewer_preferences(&mut state, "owner-1", &msg, 1000).unwrap();
    assert_eq!(
        state.participants["owner-1"].presence.preferences["item-1"]
            .stream_id
            .as_deref(),
        Some("s1")
    );
    let msg = decode_preferences(json!({"itemId": "item-1", "streamId": null})).unwrap();
    apply_viewer_preferences(&mut state, "owner-1", &msg, 1001).unwrap();
    assert_eq!(
        state.participants["owner-1"].presence.preferences["item-1"].stream_id,
        None
    );
    // Every other invalid shape nacks `invalid_payload`.
    for bad in [
        json!({"type": "viewer:media:preferences", "streamId": "s1"}),
        json!({"type": "viewer:media:preferences", "itemId": "  ", "streamId": "s1"}),
        json!({"type": "viewer:media:preferences", "itemId": "item-1"}),
        json!({"type": "viewer:media:preferences", "itemId": "item-1", "streamId": 7}),
    ] {
        let result = decode_preferences(bad.clone())
            .and_then(|msg| apply_viewer_preferences(&mut room(), "owner-1", &msg, 200));
        assert_eq!(result, Err(PresenceError::InvalidPayload), "reject {bad}");
    }
}
