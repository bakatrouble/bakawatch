//! Local-file playlist add + ready flip (G04, `PLAN.md` §2.3/§2.6).
//!
//! C2S `playlist:add:local {localMediaId, name, mimeType, sizeBytes,
//! durationSeconds?}` (owner or moderator only; the gate runs in the router
//! first): validates the payload against the old `playlistAddLocalSchema`
//! bounds, enforces `ROOM_PLAYLIST_LIMIT`, and inserts a `local_file` item
//! with `playbackMode: relay` and `ingestStatus: resolving`. The item stays
//! `resolving` until the provider publishes `local-media:ready` for that id,
//! at which point [`apply_local_ready`] flips it to `ready` (called from the
//! `local-media:ready` arm in [`crate::ws::inbound`]). Both ops bump
//! `structural_revision` and record one action-log entry; the caller fans out
//! `room:snapshot`, exactly like the [`super::playlist_cmd`] pattern.
//!
//! Name sanitization ports `sanitizeMediaTitle` (strip markup/control/bidi,
//! collapse whitespace, reject `javascript:`/`data:`, cap 256). Deviations:
//! no NFC normalization and a bidi-focused format table (see below).

use serde_json::{Value, json};

use super::playlist_cmd::{PlaylistCmdError, PlaylistCtx};
use super::state::RoomState;

/// C2S message type handled here (§2.3).
pub const ADD_LOCAL_MESSAGE_TYPE: &str = "playlist:add:local";
/// `name` bound from `mediaTitleSchema` (1–256 chars after sanitizing).
pub const MAX_NAME_CHARS: usize = 256;
/// `mimeType` bound from `playlistAddLocalSchema` (1–128 chars).
pub const MAX_MIME_CHARS: usize = 128;
/// `sizeBytes` bound from `sizeBytesSchema` (1 byte – 1 TiB).
pub const MAX_SIZE_BYTES: u64 = 1 << 40;
/// `durationSeconds` bound from `playlistAddLocalSchema` (positive, ≤24 h).
pub const MAX_DURATION_SECS: f64 = 24.0 * 60.0 * 60.0;

/// Validated `playlist:add:local` payload.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedAddLocal {
    pub local_media_id: String,
    pub name: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub duration_secs: Option<f64>,
}

/// Strict `8-4-4-4-12` hex check (mirrors `z.string().uuid()`; any version).
#[must_use]
pub fn is_uuid(value: &str) -> bool {
    if value.len() != 36 {
        return false;
    }
    for (index, byte) in value.bytes().enumerate() {
        if matches!(index, 8 | 13 | 18 | 23) {
            if byte != b'-' {
                return false;
            }
        } else if !byte.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Format (`Cf`) characters stripped alongside `is_control` (`Cc`).
/// Covers the bidi/spoofing ranges; newer additions are harmless to keep.
fn is_format_char(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x061C | 0x06DD | 0x070F | 0x08E2 | 0xFEFF | 0xFFF9..=0xFFFB
        | 0x0600..=0x0605 | 0x0890..=0x0891 | 0x200B..=0x200F | 0x202A..=0x202E
        | 0x2060..=0x2064 | 0x2066..=0x206F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A
        | 0xE0000..=0xE0FFF)
}

/// Port of `sanitizeMediaTitle`: `None` when the input is unusable after
/// sanitization, else the safe display string (≤256 chars).
#[must_use]
pub fn sanitize_media_title(raw: &str) -> Option<String> {
    let lowered = raw.trim_start().to_ascii_lowercase();
    if lowered.starts_with("javascript:") || lowered.starts_with("data:") {
        return None;
    }
    let mut kept = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c.is_control() || is_format_char(c) {
            continue;
        }
        if matches!(c, '<' | '>' | '"' | '\'' | '`') {
            continue;
        }
        kept.push(c);
    }
    let collapsed = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let mut capped: String = collapsed.chars().take(MAX_NAME_CHARS).collect();
    while capped.ends_with(char::is_whitespace) {
        capped.pop();
    }
    if capped.is_empty() {
        None
    } else {
        Some(capped)
    }
}

/// Validate the inline fields of a C2S envelope payload. Any shape or bound
/// violation is `BadPayload` (nacks `invalid_payload`).
pub fn parse_add_local(payload: &Value) -> Result<ParsedAddLocal, PlaylistCmdError> {
    let local_media_id = payload
        .get("localMediaId")
        .and_then(Value::as_str)
        .filter(|id| is_uuid(id))
        .ok_or(PlaylistCmdError::BadPayload)?
        .to_owned();
    let name = payload
        .get("name")
        .and_then(Value::as_str)
        .and_then(sanitize_media_title)
        .ok_or(PlaylistCmdError::BadPayload)?;
    let mime_type = payload
        .get("mimeType")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|m| !m.is_empty() && m.chars().count() <= MAX_MIME_CHARS)
        .ok_or(PlaylistCmdError::BadPayload)?
        .to_owned();
    let size_bytes = payload
        .get("sizeBytes")
        .and_then(Value::as_u64)
        .filter(|s| (1..=MAX_SIZE_BYTES).contains(s))
        .ok_or(PlaylistCmdError::BadPayload)?;
    let duration_secs = match payload.get("durationSeconds") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let secs = value.as_f64().ok_or(PlaylistCmdError::BadPayload)?;
            if !secs.is_finite() || secs <= 0.0 || secs > MAX_DURATION_SECS {
                return Err(PlaylistCmdError::BadPayload);
            }
            Some(secs)
        }
    };
    Ok(ParsedAddLocal {
        local_media_id,
        name,
        mime_type,
        size_bytes,
        duration_secs,
    })
}

/// Insert the `local_file` item as `resolving`: `playbackMode: relay`, the
/// caller as `localOriginUserId`, provider-declared mime/size, and the early
/// duration probe when given. Enforces the room playlist limit.
pub fn add_local(
    state: &mut RoomState,
    parsed: &ParsedAddLocal,
    caller_id: &str,
    ctx: &PlaylistCtx<'_>,
) -> Result<String, PlaylistCmdError> {
    if state.playlist.len() >= usize::try_from(ctx.playlist_limit.max(1)).unwrap_or(1) {
        return Err(PlaylistCmdError::Limit);
    }
    let id = format!("item-{}", state.structural_revision);
    let mut extra = std::collections::HashMap::new();
    extra.insert("localMediaId".to_owned(), json!(parsed.local_media_id));
    if !caller_id.is_empty() {
        extra.insert("localOriginUserId".to_owned(), json!(caller_id));
    }
    extra.insert("localMimeType".to_owned(), json!(parsed.mime_type));
    extra.insert("localSizeBytes".to_owned(), json!(parsed.size_bytes));
    if let Some(secs) = parsed.duration_secs {
        extra.insert("durationSeconds".to_owned(), json!(secs));
    }
    state.playlist.push(super::state::PlaylistItem {
        id: id.clone(),
        name: parsed.name.clone(),
        source_kind: "local_file".to_owned(),
        playback_mode: "relay".to_owned(),
        source_url: String::new(),
        playable_url: String::new(),
        ingest_status: "resolving".to_owned(),
        extra,
    });
    state.structural_revision = state.structural_revision.saturating_add(1);
    state.updated_at = ctx.now_ms;
    let mut entry = super::state::ActionLogEntry::new("playlist.add", ctx.actor_id, ctx.now_ms);
    entry.detail = Some(json!({"itemId": id, "localMediaId": parsed.local_media_id}));
    super::actionlog::append_with_limit(state, entry, ctx.action_log_limit);
    Ok(id)
}

/// Flip the first `resolving` `local_file` item for `local_media_id` to
/// `ready`, stamping the range-route path as `playable_url` (the token rides
/// on the client-built query, never in stored state). Returns whether an item
/// flipped (no item, or none still resolving, means no revision bump and no
/// log entry).
///
/// Follow-up: when an ABR set is published for this media, prefer the HLS
/// path (`/api/media/local/{id}/hls`). The ABR record lives on the meta
/// store, which this pure state helper cannot see; the publish handler
/// would need to restamp the item (or this helper take a flag).
pub fn apply_local_ready(
    state: &mut RoomState,
    local_media_id: &str,
    ctx: &PlaylistCtx<'_>,
) -> bool {
    let found = state
        .playlist
        .iter_mut()
        .find(|item| {
            item.source_kind == "local_file"
                && item.ingest_status == "resolving"
                && item
                    .extra
                    .get("localMediaId")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id == local_media_id)
        })
        .map(|item| item.id.clone());
    let Some(item_id) = found else {
        return false;
    };
    if let Some(item) = state.playlist.iter_mut().find(|i| i.id == item_id) {
        item.ingest_status = "ready".to_owned();
        item.playable_url = format!("/api/media/local/{local_media_id}");
    }
    state.structural_revision = state.structural_revision.saturating_add(1);
    state.updated_at = ctx.now_ms;
    let mut entry = super::state::ActionLogEntry::new("playlist.resolve", ctx.actor_id, ctx.now_ms);
    entry.detail =
        Some(json!({"itemId": item_id, "status": "ready", "localMediaId": local_media_id}));
    super::actionlog::append_with_limit(state, entry, ctx.action_log_limit);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::realtime::gate;
    use crate::realtime::state::{OwnerKind, Role, create_room_state};

    const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";

    fn ctx<'a>(actor: Option<&'a str>) -> PlaylistCtx<'a> {
        PlaylistCtx {
            actor_id: actor,
            now_ms: 1_700_000_000_000,
            playlist_limit: 50,
            action_log_limit: 500,
        }
    }

    fn payload() -> Value {
        json!({
            "localMediaId": UUID,
            "name": "clip.mp4",
            "mimeType": "video/mp4",
            "sizeBytes": 1024,
            "durationSeconds": 12.5,
        })
    }

    fn state() -> RoomState {
        create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
    }

    #[test]
    fn add_creates_resolving_local_file_item() {
        let mut s = state();
        let parsed = parse_add_local(&payload()).expect("valid payload");
        let before = s.structural_revision;
        let id = add_local(&mut s, &parsed, "owner-1", &ctx(Some("owner-1"))).expect("add");
        let item = s.playlist.iter().find(|i| i.id == id).expect("item kept");
        assert_eq!(item.source_kind, "local_file");
        assert_eq!(item.playback_mode, "relay");
        assert_eq!(item.ingest_status, "resolving");
        assert_eq!(item.extra["localMediaId"], UUID);
        assert_eq!(item.extra["localOriginUserId"], "owner-1");
        assert_eq!(item.extra["localMimeType"], "video/mp4");
        assert_eq!(item.extra["localSizeBytes"], 1024);
        assert_eq!(item.extra["durationSeconds"], 12.5);
        assert_eq!(s.structural_revision, before + 1);
        assert_eq!(s.action_log.len(), 1);
        assert_eq!(s.action_log[0].action, "playlist.add");
    }

    #[test]
    fn ready_flips_resolving_item_to_ready() {
        let mut s = state();
        let parsed = parse_add_local(&payload()).expect("valid payload");
        add_local(&mut s, &parsed, "owner-1", &ctx(Some("owner-1"))).expect("add");
        let before = s.structural_revision;
        assert!(apply_local_ready(&mut s, UUID, &ctx(Some("owner-1"))));
        let item = s
            .playlist
            .iter()
            .find(|i| i.extra["localMediaId"] == UUID)
            .expect("item");
        assert_eq!(item.ingest_status, "ready");
        assert_eq!(item.playable_url, format!("/api/media/local/{UUID}"));
        assert!(item.source_url.is_empty(), "source stays empty");
        assert_eq!(item.name, "clip.mp4");
        assert_eq!(item.source_kind, "local_file");
        assert_eq!(item.playback_mode, "relay");
        assert_eq!(s.structural_revision, before + 1);
        assert_eq!(s.action_log.len(), 2);
        // Unknown id flips nothing and writes nothing.
        assert!(!apply_local_ready(
            &mut s,
            "00000000-0000-4000-8000-000000000099",
            &ctx(None)
        ));
        assert_eq!(s.structural_revision, before + 1);
        // An already-ready item does not flip again.
        assert!(!apply_local_ready(&mut s, UUID, &ctx(None)));
    }

    #[test]
    fn ready_leaves_non_local_items_alone() {
        let mut s = state();
        s.playlist.push(super::super::state::PlaylistItem {
            id: "item-0".to_owned(),
            name: "remote".to_owned(),
            source_kind: "url".to_owned(),
            playback_mode: "direct".to_owned(),
            source_url: "https://cdn.example/v.mp4".to_owned(),
            playable_url: "https://cdn.example/v.mp4".to_owned(),
            ingest_status: "ready".to_owned(),
            extra: std::collections::HashMap::new(),
        });
        let before = s.playlist[0].clone();
        assert!(!apply_local_ready(&mut s, UUID, &ctx(None)));
        assert_eq!(s.playlist[0].playable_url, before.playable_url);
        assert_eq!(s.playlist[0].source_url, before.source_url);
        assert_eq!(s.playlist[0].ingest_status, before.ingest_status);
    }

    #[test]
    fn limit_reached_gives_playlist_limit() {
        let mut s = state();
        let c = PlaylistCtx {
            actor_id: Some("owner-1"),
            now_ms: 1_700_000_000_000,
            playlist_limit: 1,
            action_log_limit: 500,
        };
        let parsed = parse_add_local(&payload()).expect("valid payload");
        add_local(&mut s, &parsed, "owner-1", &c).expect("first add");
        let err = add_local(&mut s, &parsed, "owner-1", &c).expect_err("limited");
        assert_eq!(err, PlaylistCmdError::Limit);
        assert_eq!(err.code(), "playlist_limit");
    }

    #[test]
    fn invalid_uuid_is_invalid_payload() {
        for bad in [
            payload(),
            json!({"localMediaId": "not-a-uuid", "name": "n", "mimeType": "v", "sizeBytes": 1}),
            json!({"localMediaId": "", "name": "n", "mimeType": "v", "sizeBytes": 1}),
            json!({"name": "n", "mimeType": "v", "sizeBytes": 1}),
        ] {
            let p = bad;
            if p.get("localMediaId")
                .is_some_and(|v| v.as_str() == Some(UUID))
            {
                continue;
            }
            let err = parse_add_local(&p).expect_err("bad uuid");
            assert_eq!(err.code(), "invalid_payload", "{p}");
        }
        // Bounds around the valid shape.
        let mut no_name = payload();
        no_name["name"] = json!("   ");
        assert_eq!(
            parse_add_local(&no_name).expect_err("blank").code(),
            "invalid_payload"
        );
        let mut bad_mime = payload();
        bad_mime["mimeType"] = json!("");
        assert_eq!(
            parse_add_local(&bad_mime).expect_err("mime").code(),
            "invalid_payload"
        );
        let mut bad_size = payload();
        bad_size["sizeBytes"] = json!(0);
        assert_eq!(
            parse_add_local(&bad_size).expect_err("size").code(),
            "invalid_payload"
        );
        let mut bad_dur = payload();
        bad_dur["durationSeconds"] = json!(-1.0);
        assert_eq!(
            parse_add_local(&bad_dur).expect_err("dur").code(),
            "invalid_payload"
        );
    }

    #[test]
    fn guest_is_rejected_by_the_gate() {
        use crate::realtime::dispatch::join::SessionKind;
        for session in [
            SessionKind::Room,
            SessionKind::Player,
            SessionKind::Control,
            SessionKind::Embed,
        ] {
            assert!(!gate::authorize(
                session,
                Role::Guest,
                ADD_LOCAL_MESSAGE_TYPE
            ));
            assert!(gate::authorize(
                session,
                Role::Owner,
                ADD_LOCAL_MESSAGE_TYPE
            ));
            assert!(gate::authorize(
                session,
                Role::Moderator,
                ADD_LOCAL_MESSAGE_TYPE
            ));
        }
    }

    #[test]
    fn name_sanitizer_strips_markup_and_caps_length() {
        assert_eq!(sanitize_media_title("  a  b ").as_deref(), Some("a b"));
        assert_eq!(sanitize_media_title("<b>x</b>").as_deref(), Some("bx/b"));
        assert_eq!(sanitize_media_title("javascript:alert(1)"), None);
        assert_eq!(sanitize_media_title("   "), None);
        let long = "n".repeat(300);
        assert_eq!(sanitize_media_title(&long).map(|s| s.len()), Some(256));
    }
}
