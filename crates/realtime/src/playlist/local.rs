//! Local-file playlist add + ready flip.
//!
//! Reached over REST only: `POST /api/rooms/{id}/playlist/items/local` with
//! `{localMediaId, name, mimeType, sizeBytes, durationSeconds?}` (owner or
//! moderator only; the REST mutation gate runs first): validates the payload
//! against the `playlistAddLocalSchema`
//! bounds, enforces `ROOM_PLAYLIST_LIMIT`, and inserts a `local_file` item
//! with `playbackMode: relay` and `ingestStatus: resolving`. The item stays
//! `resolving` until the provider publishes `local-media:ready` for that id,
//! at which point [`apply_local_ready`] flips it to `ready` (called from the
//! `local-media:ready` arm in `bakawatch_ws::inbound`). Both ops
//! record one action-log entry; the caller fans out
//! `room:snapshot`, exactly like the [`crate::playlist::cmd`] pattern.
//!
//! Name sanitization ports `sanitizeMediaTitle` (strip markup/control/bidi,
//! collapse whitespace, reject `javascript:`/`data:`, cap 256). Deviations:
//! no NFC normalization and a bidi-focused format table (see below).

use bakawatch_schema::instant::from_unix_millis;

use crate::playlist::cmd::{PlaylistCmdError, PlaylistCtx, next_item_id, touch_resolver};
use bakawatch_schema::room::action_detail::{
    ActionLogDetail, PlaylistAddDetail, PlaylistResolveDetail, ResolveStatus,
};
use bakawatch_schema::room::{ActionLogEntry, RoomState};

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
impl TryFrom<&AddLocalParams> for ParsedAddLocal {
    type Error = PlaylistCmdError;

    fn try_from(params: &AddLocalParams) -> Result<Self, Self::Error> {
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
    let id = next_item_id(state);
    state.playlist.push(bakawatch_schema::room::PlaylistItem {
        id: id.clone(),
        name: parsed.name.clone(),
        source_kind: bakawatch_schema::room::ItemSourceKind::LocalFile,
        playback_mode: "relay".to_owned(),
        ingest_status: "resolving".to_owned(),
        duration_seconds: parsed.duration_secs,
        local_media_id: Some(parsed.local_media_id.clone()),
        local_origin_user_id: (!caller_id.is_empty()).then(|| caller_id.to_owned()),
        local_mime_type: Some(parsed.mime_type.clone()),
        local_size_bytes: Some(parsed.size_bytes),
        ..Default::default()
    });
    state.updated_at = from_unix_millis(ctx.now_ms);
    bakawatch_schema::room::rules::actionlog::append_with_limit(
        state,
        ActionLogEntry::with_detail(
            ActionLogDetail::PlaylistAdd(PlaylistAddDetail {
                item_id: id.clone(),
                url: None,
                local_media_id: Some(parsed.local_media_id.clone()),
                imported_from_playlist_id: None,
            }),
            ctx.actor_id,
            from_unix_millis(ctx.now_ms),
        ),
        ctx.action_log_limit,
    );
    Ok(id)
}

/// Flip the first `resolving` `local_file` item for `local_media_id` to
/// `ready`, stamping the range-route path as `playable_url` (the token rides
/// on the client-built query, never in stored state). Returns whether an item
/// flipped (no item, or none still resolving, means no revision bump and no
/// log entry).
pub fn apply_local_ready(
    state: &mut RoomState,
    local_media_id: &str,
    ctx: &PlaylistCtx<'_>,
) -> bool {
    let found = state
        .playlist
        .iter_mut()
        .find(|item| {
            item.source_kind == bakawatch_schema::room::ItemSourceKind::LocalFile
                && item.ingest_status == "resolving"
                && item.local_media_id.as_deref() == Some(local_media_id)
        })
        .map(|item| item.id.clone());
    let Some(item_id) = found else {
        return false;
    };
    if let Some(item) = state.playlist.iter_mut().find(|i| i.id == item_id) {
        "ready".clone_into(&mut item.ingest_status);
        item.playable_url = format!("/api/media/local/{local_media_id}");
    }
    touch_resolver(
        state,
        ctx,
        ActionLogDetail::PlaylistResolve(PlaylistResolveDetail {
            item_id,
            status: ResolveStatus::Ready,
            error: None,
            local_media_id: Some(local_media_id.to_owned()),
        }),
    );
    true
}
