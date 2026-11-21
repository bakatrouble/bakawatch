//! Playlist commands (`PLAN.md` §2.3, T12): pure [`RoomState`] ops.
//!
//! Every mutation bumps `structural_revision` and appends one T13 action-log
//! entry. The caller fans out `room:snapshot`. The socket path gates in
//! router/gate first; the REST path authorizes in
//! [`crate::api::rest::playlist_access`] first. Live store + T19 resolver wiring
//! lives in [`super::playlist_live`].

use std::collections::HashMap;

use serde_json::{Value, json};

use super::actionlog::append_with_limit;
use super::dispatch::router::{INVALID_PAYLOAD_CODE, error_event};
use super::gate::UNAUTHORIZED_CODE;
use super::state::{ActionLogEntry, PlaylistItem, RoomState};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::assert_public_http_url_resolved_with_allowlist;
use crate::media::url_safety::dns::DnsLookup;

/// `room:error` codes for playlist ops.
pub const PLAYLIST_LIMIT_CODE: &str = "playlist_limit";
pub const SSRF_BLOCKED_CODE: &str = "ssrf_blocked";
pub const RESOLVE_FAILED_CODE: &str = "resolve_failed";
pub const ITEM_NOT_FOUND_CODE: &str = "item_not_found";
/// The queue has no click-to-play: `playlist:select` is rejected with this
/// code (SYNC-144). Only `playlist:advance` moves the playing item.
pub const SELECT_LOCKED_CODE: &str = "selection_locked";

/// Playlist op failure, mapped to a `room:error` code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaylistCmdError {
    Limit,
    Ssrf(String),
    NotFound,
    OutOfRange,
    BadPayload,
    /// `playlist:select` no longer switches the playing item (SYNC-144).
    SelectLocked,
    /// The sender may not advance this way: guest `skip`, or an `ended`
    /// report whose item has not ended on the server clock (SYNC-151).
    /// Nacks as `room:error` / `unauthorized`, like the transport gate.
    Unauthorized,
}

impl PlaylistCmdError {
    /// Wire code for the `room:error` nack.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Limit => PLAYLIST_LIMIT_CODE,
            Self::Ssrf(_) => SSRF_BLOCKED_CODE,
            Self::NotFound => ITEM_NOT_FOUND_CODE,
            Self::SelectLocked => SELECT_LOCKED_CODE,
            Self::Unauthorized => UNAUTHORIZED_CODE,
            Self::OutOfRange | Self::BadPayload => INVALID_PAYLOAD_CODE,
        }
    }

    #[must_use]
    pub fn event(&self) -> Value {
        error_event(self.code(), None)
    }
}

/// C2S message types handled by T12, registered in the dispatch
/// [`Router`](super::dispatch::router::Router). `playlist:select` stays
/// registered so senders get `selection_locked`, not `invalid_payload`;
/// `playlist:advance` (SYNC-144/145/146) is the only playing-item switch.
/// The user-driven mutations (add url, add local, reorder, rename, remove,
/// retry, import) moved to REST; only the player write-backs and the
/// select/advance queue ops stay on the socket.
pub const PLAYLIST_MESSAGE_TYPES: [&str; 5] = [
    "playlist:select",
    "playlist:advance",
    "playlist:item:error",
    "playlist:item:duration",
    "playlist:item:title",
];

/// Mutation context: actor, clock, configured limits.
pub struct PlaylistCtx<'a> {
    pub actor_id: Option<&'a str>,
    pub now_ms: i64,
    pub playlist_limit: u32,
    pub action_log_limit: u32,
}

/// Bump revision and log one entry. Shared with [`super::playlist_advance`].
pub(super) fn touch(state: &mut RoomState, ctx: &PlaylistCtx<'_>, action: &str, detail: Value) {
    state.structural_revision = state.structural_revision.saturating_add(1);
    state.updated_at = ctx.now_ms;
    let mut entry = ActionLogEntry::new(action, ctx.actor_id, ctx.now_ms);
    entry.detail = Some(detail);
    append_with_limit(state, entry, ctx.action_log_limit);
}

/// Find an item by id.
fn find<'a>(
    state: &'a mut RoomState,
    item_id: &str,
) -> Result<&'a mut PlaylistItem, PlaylistCmdError> {
    state
        .playlist
        .iter_mut()
        .find(|i| i.id == item_id)
        .ok_or(PlaylistCmdError::NotFound)
}

/// Validate (SSRF gate + room limit) and insert an add URL as `resolving`.
pub fn add_resolving(
    state: &mut RoomState,
    url_raw: &str,
    name: Option<&str>,
    ctx: &PlaylistCtx<'_>,
    dns: &dyn DnsLookup,
    allow: &AllowList,
) -> Result<String, PlaylistCmdError> {
    let url = url_raw.trim();
    if url.is_empty() {
        return Err(PlaylistCmdError::BadPayload);
    }
    if state.playlist.len() >= usize::try_from(ctx.playlist_limit.max(1)).unwrap_or(1) {
        return Err(PlaylistCmdError::Limit);
    }
    assert_public_http_url_resolved_with_allowlist(url, dns, allow)
        .map_err(|e| PlaylistCmdError::Ssrf(e.to_string()))?;
    let id = format!("item-{}", state.structural_revision);
    state.playlist.push(PlaylistItem {
        id: id.clone(),
        name: name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(url)
            .to_owned(),
        source_kind: "remote_url".to_owned(),
        playback_mode: String::new(),
        source_url: url.to_owned(),
        playable_url: String::new(),
        ingest_status: "resolving".to_owned(),
        extra: HashMap::new(),
    });
    touch(
        state,
        ctx,
        "playlist.add",
        json!({"itemId": id, "url": url}),
    );
    Ok(id)
}

/// Fill a `resolving` item from a resolver result: `ready` + streams.
pub fn apply_resolved(
    state: &mut RoomState,
    item_id: &str,
    resolved: &crate::media::resolve::ResolvedMedia,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    let item = find(state, item_id)?;
    item.name.clone_from(&resolved.title);
    item.playback_mode = match resolved.playback_mode {
        crate::media::resolve::PlaybackMode::Direct => "direct",
        crate::media::resolve::PlaybackMode::Relay => "relay",
    }
    .to_owned();
    item.source_kind = "remote_url".to_owned();
    item.playable_url.clone_from(&resolved.playable_url);
    item.ingest_status = "ready".to_owned();
    item.extra.remove("ingestError");
    item.extra
        .insert("mediaStreams".to_owned(), json!(resolved.streams));
    item.extra
        .insert("textTracks".to_owned(), json!(resolved.text_tracks));
    item.extra
        .insert("audioTracks".to_owned(), json!(resolved.audio_tracks));
    item.extra.insert(
        "defaultStreamId".to_owned(),
        json!(resolved.default_stream_id),
    );
    item.extra
        .insert("isLive".to_owned(), json!(resolved.is_live));
    if let Some(d) = resolved.duration_secs {
        item.extra.insert("durationSeconds".to_owned(), json!(d));
    }
    match &resolved.author {
        Some(author) => {
            item.extra.insert("author".to_owned(), json!(author));
        }
        None => {
            item.extra.remove("author");
        }
    }
    touch(
        state,
        ctx,
        "playlist.resolve",
        json!({"itemId": item_id, "status": "ready"}),
    );
    Ok(())
}

/// Mark an item `error` with the resolver message.
pub fn apply_resolve_error(
    state: &mut RoomState,
    item_id: &str,
    message: &str,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    let item = find(state, item_id)?;
    item.ingest_status = "error".to_owned();
    item.extra.insert("ingestError".to_owned(), json!(message));
    touch(
        state,
        ctx,
        "playlist.resolve",
        json!({"itemId": item_id, "status": "error", "error": message}),
    );
    Ok(())
}

/// Restart the room timeline at 0 without touching the paused flag: the
/// newly playing item starts from its beginning. `server_now_ms` advances
/// monotonically, like the playback mutations do. Shared with
/// [`super::playlist_advance`], which additionally unpauses.
pub(super) fn reset_timeline(state: &mut RoomState, now_ms: i64) {
    state.playback.timeline_anchor_ms = 0;
    state.playback.server_now_ms = state.playback.server_now_ms.saturating_add(1).max(now_ms);
}

/// Move the item at `from` to `to`, tracking the current item by id. The
/// same item keeps playing, so the timeline is untouched (no reset).
pub fn reorder(
    state: &mut RoomState,
    from: usize,
    to: usize,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    let len = state.playlist.len();
    if from >= len || to >= len {
        return Err(PlaylistCmdError::OutOfRange);
    }
    let current_id = state
        .playlist
        .get(state.current_index)
        .map(|i| i.id.clone());
    let item = state.playlist.remove(from);
    state.playlist.insert(to, item);
    state.current_index = current_id
        .and_then(|id| state.playlist.iter().position(|i| i.id == id))
        .unwrap_or(0);
    touch(
        state,
        ctx,
        "playlist.reorder",
        json!({"from": from, "to": to}),
    );
    Ok(())
}

/// Rename an item by id.
pub fn rename(
    state: &mut RoomState,
    item_id: &str,
    name: &str,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    if name.trim().is_empty() {
        return Err(PlaylistCmdError::BadPayload);
    }
    find(state, item_id)?.name = name.to_owned();
    touch(
        state,
        ctx,
        "playlist.rename",
        json!({"itemId": item_id, "name": name}),
    );
    Ok(())
}

/// Remove an item by id, keeping `currentIndex` valid. Removing the item
/// that is playing hands playback to the next item (or to nothing), so the
/// timeline restarts at 0; removing any other item leaves the playing item
/// and its timeline untouched.
pub fn remove(
    state: &mut RoomState,
    item_id: &str,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    let at = state
        .playlist
        .iter()
        .position(|i| i.id == item_id)
        .ok_or(PlaylistCmdError::NotFound)?;
    let removed_current = at == state.current_index;
    state.playlist.remove(at);
    if state.playlist.is_empty() {
        state.current_index = 0;
    } else {
        if at < state.current_index {
            state.current_index -= 1;
        }
        state.current_index = state.current_index.min(state.playlist.len() - 1);
    }
    if removed_current {
        reset_timeline(state, ctx.now_ms);
    }
    touch(state, ctx, "playlist.remove", json!({"itemId": item_id}));
    Ok(())
}

/// Reset an item to `resolving` so the caller can re-run the resolver.
pub fn retry_reset(
    state: &mut RoomState,
    item_id: &str,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    let item = find(state, item_id)?;
    item.ingest_status = "resolving".to_owned();
    item.extra.remove("ingestError");
    item.extra.remove("error");
    touch(state, ctx, "playlist.retry", json!({"itemId": item_id}));
    Ok(())
}

/// Player write-back: record a playback error message for an item.
pub fn item_error(
    state: &mut RoomState,
    item_id: &str,
    message: &str,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    find(state, item_id)?
        .extra
        .insert("error".to_owned(), json!(message));
    touch(
        state,
        ctx,
        "playlist.item_error",
        json!({"itemId": item_id, "error": message}),
    );
    Ok(())
}

/// Player write-back: record duration seconds for an item.
pub fn item_duration(
    state: &mut RoomState,
    item_id: &str,
    secs: f64,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    if !secs.is_finite() || secs < 0.0 {
        return Err(PlaylistCmdError::BadPayload);
    }
    find(state, item_id)?
        .extra
        .insert("durationSeconds".to_owned(), json!(secs));
    touch(
        state,
        ctx,
        "playlist.item_duration",
        json!({"itemId": item_id, "durationSeconds": secs}),
    );
    Ok(())
}

/// Player write-back: set an item's title.
pub fn item_title(
    state: &mut RoomState,
    item_id: &str,
    title: &str,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    find(state, item_id)?.name = title.to_owned();
    touch(
        state,
        ctx,
        "playlist.item_title",
        json!({"itemId": item_id, "title": title}),
    );
    Ok(())
}
