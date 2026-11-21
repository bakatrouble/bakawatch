//! Local-file playlist add + ready flip (G04, `PLAN.md` §2.3/§2.6).
//!
//! C2S `playlist:add:local {localMediaId, name, mimeType, sizeBytes,
//! durationSeconds?}` (owner or moderator only; the gate runs in the router
//! first): validates the payload against the `playlistAddLocalSchema`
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

/// Transport-neutral `add:local` fields. The socket decoded its
/// `PlaylistAddLocalMessage` into this shape; the REST handler builds it from
/// its JSON body. Validation bounds are unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct AddLocalParams {
    /// Provider's local media id (uuid).
    pub local_media_id: String,
    /// Display title (sanitized).
    pub name: String,
    /// Provider-declared MIME type.
    pub mime_type: String,
    /// File size in bytes.
    pub size_bytes: u64,
    /// Early duration probe in seconds, when known.
    pub duration_seconds: Option<f64>,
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

/// Validate decoded `add:local` fields. Serde already enforced the JSON
/// shapes on the transport; the bounds below (uuid id, sanitized name,
/// trimmed MIME, size range, finite positive duration) match the
/// `playlistAddLocalSchema` reads. Any violation is `BadPayload`.
pub fn parse_add_local(params: &AddLocalParams) -> Result<ParsedAddLocal, PlaylistCmdError> {
    if !is_uuid(&params.local_media_id) {
        return Err(PlaylistCmdError::BadPayload);
    }
    let name = sanitize_media_title(&params.name).ok_or(PlaylistCmdError::BadPayload)?;
    let mime_type = params.mime_type.trim();
    if mime_type.is_empty() || mime_type.chars().count() > MAX_MIME_CHARS {
        return Err(PlaylistCmdError::BadPayload);
    }
    if !(1..=MAX_SIZE_BYTES).contains(&params.size_bytes) {
        return Err(PlaylistCmdError::BadPayload);
    }
    let duration_secs = match params.duration_seconds {
        None => None,
        Some(secs) => {
            if !secs.is_finite() || secs <= 0.0 || secs > MAX_DURATION_SECS {
                return Err(PlaylistCmdError::BadPayload);
            }
            Some(secs)
        }
    };
    Ok(ParsedAddLocal {
        local_media_id: params.local_media_id.clone(),
        name,
        mime_type: mime_type.to_owned(),
        size_bytes: params.size_bytes,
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
#[path = "playlist_local_tests.rs"]
mod tests;
