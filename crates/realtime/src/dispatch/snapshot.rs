//! `room:snapshot` projection.
//!
//! The snapshot serializes the room state through a public projection: the
//! room-security block goes through
//! [`bakawatch_schema::room::public_projection`] so
//! `joinPasswordHash` / `joinPasswordSalt` never leave the server, and the
//! action log uses the T13 newest-first helper
//! ([`bakawatch_schema::room::action_log_newest_first`]).

use serde_json::Value;

use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::RoomSnapshotMessage;
use bakawatch_schema::shared::room::snapshot::snapshot_payload;

// Build the `room:snapshot` S2C envelope for `state`.
//
// Shape: `{type: "room:snapshot", roomId, payload: {...}}`. The payload
// carries the public security view (no hash/salt), the effective YouTube
// IFrame value (room override over `youtube_iframe_default`),
// the display name (null when unset), the permanence flag,
// and the action log newest-first. Unknown future state fields
// ride along via the normal struct serialization of the whitelisted fields
// below.
//
/// @channel /api/ws
/// Receive the full room snapshot.
/// Sent on join and after every mutation; the client replaces its state.
/// @tag room
/// @receive RoomSnapshot: $RoomSnapshotMessage
/// @openapi message RoomSnapshot
/// name: room:snapshot
#[must_use]
pub fn build_snapshot_value(state: &RoomState, youtube_iframe_default: bool) -> Value {
    serde_json::to_value(RoomSnapshotMessage::new(
        state.room_id.clone(),
        snapshot_payload(
            state,
            youtube_iframe_default,
            bakawatch_store::slugs::is_permanent(state),
        ),
    ))
    .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bakawatch_schema::room::create_room_state;
    use bakawatch_schema::room::{ActionLogEntry, OwnerKind};

    #[test]
    fn snapshot_never_contains_password_hash_or_salt() {
        let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        crate::identity::argon::set_join_password(&mut s, "s3cret-password", 101)
            .expect("set password");
        let text = serde_json::to_string(&build_snapshot_value(&s, false)).expect("serialize");
        for leaked in ["joinPasswordHash", "joinPasswordSalt"] {
            assert!(!text.contains(leaked), "secret leaked: {leaked}");
        }
        assert!(text.contains("joinPasswordEnabled"));
        assert!(text.contains("\"type\":\"room:snapshot\""));
    }

    #[test]
    fn snapshot_carries_permanent() {
        let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        // Custom slug: effectively permanent even without the flag.
        let snap = build_snapshot_value(&s, false);
        assert_eq!(snap["payload"]["permanent"], true);
        // Random shape: the flag decides.
        s.room_id = bakawatch_store::slugs::generate_random_slug();
        let snap = build_snapshot_value(&s, false);
        assert_eq!(snap["payload"]["permanent"], false);
        s.permanent = true;
        let snap = build_snapshot_value(&s, false);
        assert_eq!(snap["payload"]["permanent"], true);
    }

    #[test]
    fn snapshot_carries_display_name_null_when_unset() {
        use crate::room::display_name::set_display_name;
        let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        let snap = build_snapshot_value(&s, false);
        assert!(snap["payload"]["displayName"].is_null());
        set_display_name(&mut s, Some("Lounge"), 101).expect("set");
        let snap = build_snapshot_value(&s, false);
        assert_eq!(snap["payload"]["displayName"], "Lounge");
    }

    #[test]
    fn snapshot_carries_item_author_when_stamped() {
        use std::collections::HashMap;
        let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        s.playlist.push(bakawatch_schema::room::PlaylistItem {
            sponsor_segments: Vec::new(),
            chapters: Vec::new(),
            id: "item-1".to_owned(),
            name: "Some Video".to_owned(),
            source_kind: "remote_url".to_owned(),
            playback_mode: "direct".to_owned(),
            source_url: "https://example.com/v.mp4".to_owned(),
            playable_url: "https://example.com/v.mp4".to_owned(),
            ingest_status: "ready".to_owned(),
            extra: HashMap::from([("author".to_owned(), serde_json::json!("Some Channel"))]),
        });
        let snap = build_snapshot_value(&s, false);
        assert_eq!(
            snap["payload"]["state"]["playlist"][0]["author"],
            "Some Channel"
        );
    }

    #[test]
    fn snapshot_action_log_is_newest_first() {
        let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        for i in 0..3 {
            crate::room::state::append_action_log(
                &mut s,
                ActionLogEntry::new(&format!("e{i}"), None, i),
                500,
            );
        }
        let snap = build_snapshot_value(&s, false);
        let actions: Vec<&str> = snap["payload"]["actionLog"]
            .as_array()
            .expect("actionLog array")
            .iter()
            .map(|e| e["action"].as_str().expect("action str"))
            .collect();
        assert_eq!(actions, vec!["e2", "e1", "e0"]);
    }

    #[test]
    fn snapshot_carries_effective_youtube_iframe() {
        use crate::room::security::set_youtube_iframe;
        let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        // No override: the server default shines through.
        let snap = build_snapshot_value(&s, true);
        assert_eq!(snap["payload"]["youtubeIframe"], true);
        assert!(snap["payload"]["youtubeIframeOverride"].is_null());
        // An override wins over the default either way.
        set_youtube_iframe(&mut s, Some(false), 101);
        let snap = build_snapshot_value(&s, true);
        assert_eq!(snap["payload"]["youtubeIframe"], false);
        assert_eq!(snap["payload"]["youtubeIframeOverride"], false);
    }
}
