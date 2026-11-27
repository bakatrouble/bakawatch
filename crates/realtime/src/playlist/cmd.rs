//! Playlist commands: pure [`RoomState`] ops.
//!
//! Every mutation appends one T13 action-log
//! entry. The caller fans out `room:snapshot`. The socket path gates in
//! router/gate first; the REST path authorizes in its `playlist_access`
//! module first. Live store + T19 resolver wiring
//! lives in [`crate::resolve::live`].

use bakawatch_schema::instant::from_unix_millis;

use crate::dispatch::router::{INVALID_PAYLOAD_CODE, error_event};
use crate::room::actionlog::append_with_limit;
use crate::room::gate::UNAUTHORIZED_CODE;
use bakawatch_egress::guard::{
    AllowList, DnsLookup, assert_public_http_url_resolved_with_allowlist,
};
use bakawatch_schema::room::action_detail::{
    ActionLogDetail, PlaylistAddDetail, PlaylistItemDetail, PlaylistReorderDetail,
    PlaylistResolveDetail, ResolveStatus,
};
use bakawatch_schema::room::{ActionLogEntry, PlaylistItem, RoomState};
use bakawatch_schema::ws::ServerMessage;

/// `room:error` codes for playlist ops.
pub const PLAYLIST_LIMIT_CODE: &str = "playlist_limit";
pub const SSRF_BLOCKED_CODE: &str = "ssrf_blocked";
pub const RESOLVE_FAILED_CODE: &str = "resolve_failed";
pub const ITEM_NOT_FOUND_CODE: &str = "item_not_found";
/// The queue has no click-to-play: `playlist:select` is rejected with this
/// code. Only `playlist:advance` moves the playing item.
pub const SELECT_LOCKED_CODE: &str = "selection_locked";

/// Playlist op failure, mapped to a `room:error` code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaylistCmdError {
    Limit,
    Ssrf(String),
    NotFound,
    OutOfRange,
    BadPayload,
    /// `playlist:select` no longer switches the playing item.
    SelectLocked,
    /// The sender may not advance this way: guest `skip`, or an `ended`
    /// report whose item has not ended on the server clock.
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
    pub fn event(&self) -> ServerMessage {
        error_event(self.code(), None)
    }
}

/// C2S message types handled by T12, registered in the dispatch
/// [`Router`](crate::dispatch::router::Router). `playlist:select` stays
/// registered so senders get `selection_locked`, not `invalid_payload`;
/// `playlist:advance` is the only playing-item switch.
/// The user-driven mutations (add url, add local, reorder, remove,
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

/// Log one entry and stamp `updated_at`. The commit that stores the mutation
/// moves the live revision. Shared with [`crate::playlist::advance`].
pub(crate) fn touch(state: &mut RoomState, ctx: &PlaylistCtx<'_>, detail: ActionLogDetail) {
    state.updated_at = from_unix_millis(ctx.now_ms);
    append_with_limit(
        state,
        ActionLogEntry::with_detail(detail, ctx.actor_id, from_unix_millis(ctx.now_ms)),
        ctx.action_log_limit,
    );
}

/// Log one resolver write-back. Resolver output is Valkey-only unless it
/// changes a durable field, and the commit decides that from the record: this
/// only logs and stamps `updated_at`. Clients order frames by the live
/// revision, which the resolver commit moves like any other commit.
pub(crate) fn touch_resolver(
    state: &mut RoomState,
    ctx: &PlaylistCtx<'_>,
    detail: ActionLogDetail,
) {
    touch(state, ctx, detail);
}

/// A fresh item id: `item-{revision}`, where `revision` is the live revision
/// the commit starts from. Each commit moves the revision, so the ids of
/// successive commits differ. Several adds in one commit step past the ids
/// already in the playlist.
pub(crate) fn next_item_id(state: &RoomState) -> String {
    let mut n = state.revision;
    loop {
        let id = format!("item-{n}");
        if !state.playlist.iter().any(|item| item.id == id) {
            return id;
        }
        n = n.saturating_add(1);
    }
}

/// Find an item by id.
pub(crate) fn find<'a>(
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
    let id = next_item_id(state);
    state.playlist.push(PlaylistItem {
        id: id.clone(),
        name: name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(url)
            .to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        source_url: url.to_owned(),
        ingest_status: "resolving".to_owned(),
        ..PlaylistItem::default()
    });
    touch(
        state,
        ctx,
        ActionLogDetail::PlaylistAdd(PlaylistAddDetail {
            item_id: id.clone(),
            url: Some(url.to_owned()),
            local_media_id: None,
            imported_from_playlist_id: None,
        }),
    );
    Ok(id)
}

/// Fill a `resolving` item from a resolver result: `ready` + streams.
pub fn apply_resolved(
    state: &mut RoomState,
    item_id: &str,
    resolved: &bakawatch_media::model::ResolvedMedia,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    let item = find(state, item_id)?;
    item.name.clone_from(&resolved.title);
    let mode = match resolved.playback_mode {
        bakawatch_schema::shared::PlaybackMode::Direct => "direct",
        bakawatch_schema::shared::PlaybackMode::Relay => "relay",
    };
    mode.clone_into(&mut item.playback_mode);
    item.source_kind = bakawatch_schema::room::ItemSourceKind::RemoteUrl;
    item.playable_url.clone_from(&resolved.playable_url);
    "ready".clone_into(&mut item.ingest_status);
    item.ingest_error = None;
    item.media_streams.clone_from(&resolved.streams);
    item.text_tracks.clone_from(&resolved.text_tracks);
    item.audio_tracks.clone_from(&resolved.audio_tracks);
    item.unavailable_text_tracks
        .clone_from(&resolved.unavailable_text_tracks);
    item.default_stream_id
        .clone_from(&resolved.default_stream_id);
    item.is_live = Some(resolved.is_live);
    item.chapters.clone_from(&resolved.chapters);
    item.sponsor_segments.clone_from(&resolved.sponsor_segments);
    // A resolved thumbnail (Jellyfin `Images/Primary`, already minted) is
    // served as the item's thumbnail; without one, a stale value is dropped
    // so the generated-thumbnail job can run again.
    item.thumbnail_url.clone_from(&resolved.thumbnail_url);
    if let Some(secs) = resolved.duration_secs {
        item.duration_seconds = Some(duration_f64(secs));
    }
    item.author.clone_from(&resolved.author);
    touch_resolver(
        state,
        ctx,
        ActionLogDetail::PlaylistResolve(PlaylistResolveDetail {
            item_id: item_id.to_owned(),
            status: ResolveStatus::Ready,
            error: None,
            local_media_id: None,
        }),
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
    "error".clone_into(&mut item.ingest_status);
    item.ingest_error = Some(message.to_owned());
    touch_resolver(
        state,
        ctx,
        ActionLogDetail::PlaylistResolve(PlaylistResolveDetail {
            item_id: item_id.to_owned(),
            status: ResolveStatus::Error,
            error: Some(message.to_owned()),
            local_media_id: None,
        }),
    );
    Ok(())
}

/// Whole seconds from the resolver as the item's duration (exact up to 2^53).
#[allow(
    clippy::cast_precision_loss,
    reason = "resolver durations are whole seconds far below 2^53"
)]
fn duration_f64(secs: u64) -> f64 {
    secs as f64
}

/// Restart the room timeline at 0 without touching the paused flag: the
/// newly playing item starts from its beginning. `server_now_ms` advances
/// monotonically, like the playback mutations do. Shared with
/// [`crate::playlist::advance`], which additionally unpauses.
pub(super) fn reset_timeline(state: &mut RoomState, now_ms: i64) {
    state.playback.timeline_anchor_ms = 0;
    state.playback.server_now_ms = state.playback.server_now_ms.saturating_add(1).max(now_ms);
    // SponsorBlock skip state (pending skip, cancellations, undo target)
    // describes the item that was playing; the new head starts clean.
    state.playback.sponsor = None;
    // Shared pointers point at the item that was playing.
    state.playback.pointers.clear();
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
    let current_id = state.playlist.first().map(|i| i.id.clone());
    let item = state.playlist.remove(from);
    state.playlist.insert(to, item);
    // The head is the current item: a reorder that moves it makes the new
    // head current, and the timeline restarts from 0.
    if state.playlist.first().map(|i| i.id.clone()) != current_id {
        reset_timeline(state, ctx.now_ms);
    }
    touch(
        state,
        ctx,
        ActionLogDetail::PlaylistReorder(PlaylistReorderDetail { from, to }),
    );
    Ok(())
}

/// Remove an item by id. The head is the current item: removing it hands
/// playback to the next item (or to nothing), so the timeline restarts at 0;
/// removing any other item leaves the current item and its timeline
/// untouched.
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
    let removed_current = at == 0;
    state.playlist.remove(at);
    if removed_current {
        reset_timeline(state, ctx.now_ms);
    }
    touch(
        state,
        ctx,
        ActionLogDetail::PlaylistRemove(PlaylistItemDetail {
            item_id: item_id.to_owned(),
        }),
    );
    Ok(())
}

/// Reset an item to `resolving` so the caller can re-run the resolver.
pub fn retry_reset(
    state: &mut RoomState,
    item_id: &str,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    let item = find(state, item_id)?;
    "resolving".clone_into(&mut item.ingest_status);
    item.ingest_error = None;
    touch(
        state,
        ctx,
        ActionLogDetail::PlaylistRetry(PlaylistItemDetail {
            item_id: item_id.to_owned(),
        }),
    );
    Ok(())
}
