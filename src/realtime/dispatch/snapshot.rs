//! `room:snapshot` projection (`PLAN.md` §2.3, T09).
//!
//! The snapshot serializes the room state through a public projection: the
//! room-security block goes through
//! [`crate::realtime::room_security::public_projection`] so
//! `joinPasswordHash` / `joinPasswordSalt` never leave the server, and the
//! action log uses the T13 newest-first helper
//! ([`crate::realtime::actionlog::action_log_newest_first`]).

use serde_json::{Value, json};

use super::super::{
    actionlog, room_security, state::RoomState, state::is_permanent,
    state::youtube_iframe_effective,
};

/// Build the `room:snapshot` S2C envelope for `state`.
///
/// Shape: `{type: "room:snapshot", roomId, payload: {...}}`. The payload
/// carries the public security view (no hash/salt), the effective YouTube
/// IFrame value (room override over `youtube_iframe_default`, SYNC-115),
/// the display name (null when unset, SYNC-150), the permanence flag
/// (SYNC-160), and the action log newest-first. Unknown future state fields
/// ride along via the normal struct serialization of the whitelisted fields
/// below.
#[must_use]
pub fn build_snapshot_value(state: &RoomState, youtube_iframe_default: bool) -> Value {
    json!({
        "type": "room:snapshot",
        "roomId": state.room_id,
        "payload": {
            "roomId": state.room_id,
            "ownerId": state.owner_id,
            "displayName": state.display_name,
            "playlist": state.playlist,
            "currentIndex": state.current_index,
            "playback": state.playback,
            "participants": state.participants,
            "actionLog": actionlog::action_log_newest_first(state),
            "roomSecurity": room_security::public_projection(state),
            "youtubeIframe": youtube_iframe_effective(state, youtube_iframe_default),
            "youtubeIframeOverride": state.youtube_iframe,
            "permanent": is_permanent(state),
            "updatedAt": state.updated_at,
            "generation": state.generation,
            "structuralRevision": state.structural_revision,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::state::{ActionLogEntry, OwnerKind, create_room_state};
    use super::*;

    #[test]
    fn snapshot_never_contains_password_hash_or_salt() {
        let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        super::super::super::room_security::set_join_password(&mut s, "s3cret-password", 101)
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
        s.room_id = crate::realtime::slugs::generate_random_slug();
        let snap = build_snapshot_value(&s, false);
        assert_eq!(snap["payload"]["permanent"], false);
        s.permanent = true;
        let snap = build_snapshot_value(&s, false);
        assert_eq!(snap["payload"]["permanent"], true);
    }

    #[test]
    fn snapshot_carries_display_name_null_when_unset() {
        use super::super::super::room_display_name::set_display_name;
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
        s.playlist.push(super::super::super::state::PlaylistItem {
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
        assert_eq!(snap["payload"]["playlist"][0]["author"], "Some Channel");
    }

    #[test]
    fn snapshot_action_log_is_newest_first() {
        let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        for i in 0..3 {
            super::super::super::state::append_action_log(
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
        use super::super::super::room_security::set_youtube_iframe;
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
