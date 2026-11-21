//! SYNC-148: an `add:url` row appears while metadata is still fetching.
use std::net::IpAddr;
use std::str::FromStr as _;

use serde_json::json;

use super::{SyncOutcome, apply_sync_op};
use crate::media::resolve::{PlaybackMode, ResolvedMedia, SourceKind, TextTrack};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::dns::{DnsLookup, DnsLookupError};
use crate::realtime::playlist_cmd::{PlaylistCtx, apply_resolve_error, apply_resolved};
use crate::realtime::{OwnerKind, create_room_state};
use crate::ws::schema::{PlaylistCommand, decode_playlist_command};

struct PublicDns;

impl DnsLookup for PublicDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        match hostname {
            "example.com" => Ok(vec![IpAddr::from_str("93.184.216.34").expect("fixture ip")]),
            _ => Err(DnsLookupError::Failed(hostname.to_owned())),
        }
    }
}

fn ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: Some("u1"),
        now_ms: 1_700_000_000_000,
        playlist_limit: 50,
        action_log_limit: 500,
    }
}

fn add_url(state: &mut crate::realtime::RoomState) -> (String, String) {
    let url = "https://example.com/v.mp4".to_owned();
    let cmd: PlaylistCommand = decode_playlist_command(
        "playlist:add:url",
        &serde_json::json!({"type": "playlist:add:url", "url": url}),
    )
    .expect("envelope decodes");
    let outcome = apply_sync_op(state, &cmd, &ctx(), &PublicDns, &AllowList::empty(), true)
        .expect("add:url applies");
    let SyncOutcome::Resolve {
        item_id, url: back, ..
    } = outcome
    else {
        panic!("add:url must ask for a resolve, got Done");
    };
    assert_eq!(back, url);
    (item_id, url)
}

fn resolved_media() -> ResolvedMedia {
    ResolvedMedia {
        source_url: "https://example.com/v.mp4".to_owned(),
        playable_url: "https://example.com/v.mp4".to_owned(),
        title: "Real Title".to_owned(),
        duration_secs: Some(90),
        author: None,
        playback_mode: PlaybackMode::Direct,
        source_kind: SourceKind::Direct,
        streams: Vec::new(),
        default_stream_id: None,
        text_tracks: Vec::<TextTrack>::new(),
        audio_tracks: Vec::new(),
        is_live: false,
        paired_hls: None,
    }
}

#[test]
fn add_url_leaves_resolving_row_before_resolve_finishes() {
    let mut state = create_room_state("r1", "u1", OwnerKind::User, 1_700_000_000_000);
    let (item_id, url) = add_url(&mut state);
    // Before any resolver runs, the row is already in the snapshot state.
    assert_eq!(state.playlist.len(), 1);
    let item = state
        .playlist
        .iter()
        .find(|i| i.id == item_id)
        .expect("row kept");
    assert_eq!(item.ingest_status, "resolving");
    assert_eq!(item.name, url, "URL is the name until metadata lands");
    assert_eq!(item.source_url, url);
    assert!(
        item.playable_url.is_empty(),
        "no playable URL while resolving"
    );
}

#[test]
fn completed_resolve_keeps_id_and_updates_name() {
    let mut state = create_room_state("r1", "u1", OwnerKind::User, 1_700_000_000_000);
    let (item_id, _) = add_url(&mut state);
    apply_resolved(&mut state, &item_id, &resolved_media(), &ctx()).expect("resolve applies");
    assert_eq!(state.playlist.len(), 1, "no duplicate row");
    let item = state
        .playlist
        .iter()
        .find(|i| i.id == item_id)
        .expect("same id kept");
    assert_eq!(item.name, "Real Title");
    assert_eq!(item.ingest_status, "ready");
    assert_eq!(item.playable_url, "https://example.com/v.mp4");
}

#[test]
fn failed_resolve_sets_error_and_keeps_row() {
    let mut state = create_room_state("r1", "u1", OwnerKind::User, 1_700_000_000_000);
    let (item_id, url) = add_url(&mut state);
    apply_resolve_error(&mut state, &item_id, "metadata failed", &ctx()).expect("error applies");
    assert_eq!(state.playlist.len(), 1, "failed row stays removable");
    let item = state
        .playlist
        .iter()
        .find(|i| i.id == item_id)
        .expect("row kept");
    assert_eq!(item.ingest_status, "error");
    assert_eq!(item.name, url, "URL name kept so the row is identifiable");
    assert_eq!(
        item.extra.get("ingestError"),
        Some(&json!("metadata failed"))
    );
}

/// Typed decode coverage for all eleven playlist commands: each valid
/// envelope decodes, and each invalid shape fails the struct decode (the
/// transport maps the failure to `invalid_payload`, like the old reads).
#[test]
fn playlist_decode_accepts_valid_and_rejects_bad_shapes() {
    use crate::ws::schema::decode_playlist_command;
    fn envelope(msg_type: &str, fields: serde_json::Value) -> serde_json::Value {
        let mut envelope = fields;
        envelope.as_object_mut().expect("fields object").insert(
            "type".to_owned(),
            serde_json::Value::String(msg_type.to_owned()),
        );
        envelope
    }
    // One valid envelope per command.
    for (msg_type, fields) in [
        (
            "playlist:add:url",
            json!({"url": "https://example.com/v.mp4"}),
        ),
        (
            "playlist:add:local",
            json!({
                "localMediaId": "550e8400-e29b-41d4-a716-446655440000",
                "name": "clip.mp4",
                "mimeType": "video/mp4",
                "sizeBytes": 1024,
            }),
        ),
        ("playlist:select", json!({"index": 1})),
        ("playlist:select", json!({})),
        (
            "playlist:advance",
            json!({"itemId": "item-1", "reason": "skip"}),
        ),
        ("playlist:reorder", json!({"from": 0, "to": 1})),
        (
            "playlist:rename",
            json!({"itemId": "item-1", "name": "New"}),
        ),
        ("playlist:remove", json!({"itemId": "item-1"})),
        ("playlist:retry", json!({"itemId": "item-1"})),
        (
            "playlist:item:error",
            json!({"itemId": "item-1", "error": "boom"}),
        ),
        (
            "playlist:item:duration",
            json!({"itemId": "item-1", "durationSeconds": 90.0}),
        ),
        (
            "playlist:item:duration",
            json!({"itemId": "item-1", "durationMs": 90_000.0}),
        ),
        (
            "playlist:item:title",
            json!({"itemId": "item-1", "title": "Title"}),
        ),
    ] {
        decode_playlist_command(msg_type, &envelope(msg_type, fields.clone()))
            .unwrap_or_else(|_| panic!("valid {msg_type} decodes: {fields}"));
    }
    // Each invalid shape fails the struct decode.
    for (msg_type, fields) in [
        ("playlist:add:url", json!({})),
        ("playlist:add:url", json!({"url": 42})),
        (
            "playlist:add:local",
            json!({"localMediaId": "550e8400-e29b-41d4-a716-446655440000", "mimeType": "v", "sizeBytes": 1}),
        ),
        (
            "playlist:advance",
            json!({"itemId": "item-1", "reason": "bogus"}),
        ),
        ("playlist:advance", json!({"itemId": "item-1"})),
        ("playlist:reorder", json!({"from": 0})),
        ("playlist:reorder", json!({"from": "a", "to": 1})),
        ("playlist:rename", json!({"itemId": "item-1"})),
        ("playlist:remove", json!({})),
        ("playlist:retry", json!({})),
        ("playlist:item:error", json!({"itemId": "item-1"})),
        (
            "playlist:item:duration",
            json!({"itemId": "item-1", "durationSeconds": "long"}),
        ),
        ("playlist:item:title", json!({"itemId": "item-1"})),
        ("playlist:nope", json!({})),
    ] {
        assert!(
            decode_playlist_command(msg_type, &envelope(msg_type, fields.clone())).is_err(),
            "reject {msg_type} {fields}"
        );
    }
}
