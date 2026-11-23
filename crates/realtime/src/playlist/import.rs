//! Playlist import over WS.
//!
//! `playlist:import {previewId, entryIds[]}` (owner or moderator only; the
//! gate runs in the router before this module): the preview is loaded by id
//! (missing or expired gives `room:error` / `preview_not_found`), the room id
//! and the caller id must both match the preview record (else `room:error` /
//! `unauthorized`, without revealing the record), then each requested entry
//! is added or reported on its own:
//!
//! - unknown entry id → `skipped` with reason `unknown_entry`;
//! - duplicate of a live playlist item or of an earlier entry in this import
//!   (re-checked now against the live playlist) → `skipped` / `duplicate`;
//! - no free playlist slot left → `skipped` / `playlist_limit`;
//! - entry flagged unavailable in the preview → `failed` with that reason;
//! - otherwise the item is added with `ingestStatus: resolving` through the
//!   T12 add path ([`add_resolving`](crate::playlist::cmd::add_resolving)),
//!   so the per-entry SSRF gate still applies (a rejection gives `failed`
//!   with its reason). No resolver runs per entry here: resolution stays lazy.
//!
//! Each added item bumps `structural_revision` and records one `playlist.add`
//! action-log entry whose detail carries `importedFromPlaylistId`; the item
//! itself stores the same id in its extra fields. The caller answers with
//! `playlist:import:result {added[], skipped[], failed[]}` on its own socket,
//! and the room gets `room:snapshot` through the existing fan-out.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::dispatch::router::{INVALID_PAYLOAD_CODE, error_event};
use crate::playlist::cmd::{PLAYLIST_LIMIT_CODE, PlaylistCmdError, PlaylistCtx, add_resolving};
use crate::playlist::preview::{PreviewRecord, canonical_video_url};
use crate::room::gate::UNAUTHORIZED_CODE;
use bakawatch_media::url_safety::guard::{AllowList, DnsLookup};
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::{AddedItemView, EntryIssueView, ImportResultMessage};

/// C2S message type handled here.
pub const IMPORT_MESSAGE_TYPE: &str = "playlist:import";
/// S2C result type.
pub const IMPORT_RESULT_TYPE: &str = "playlist:import:result";
/// `room:error` code when the preview id is unknown or expired.
pub const PREVIEW_NOT_FOUND_CODE: &str = "preview_not_found";
/// `skipped` reason for an entry id the preview does not contain.
pub const UNKNOWN_ENTRY_REASON: &str = "unknown_entry";
/// `skipped` reason for a re-checked duplicate.
pub const DUPLICATE_REASON: &str = "duplicate";

/// One successfully imported entry: the preview id plus the new item id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedItem {
    /// Preview entry id (`entry-{index}`).
    pub entry_id: String,
    /// New playlist item id.
    pub item_id: String,
}

/// One entry that was not added: preview id plus the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryIssue {
    /// Preview entry id (or the unknown id the client sent).
    pub entry_id: String,
    /// `unknown_entry` / `duplicate` / `playlist_limit`, or the failure reason.
    pub reason: String,
}

/// Per-entry import outcome: added items plus skipped/failed entries.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ImportOutcome {
    /// Entries that became playlist items (in request order).
    pub added: Vec<AddedItem>,
    /// Entries not added without an error (`unknown_entry`, `duplicate`,
    /// `playlist_limit`).
    pub skipped: Vec<EntryIssue>,
    /// Entries not added because of an error (unavailable, SSRF).
    pub failed: Vec<EntryIssue>,
}

/// Parse the import payload: non-empty `previewId` plus an `entryIds` array
/// of strings. `None` means the sender gets `invalid_payload`. The empty id
/// check stays here because an empty id is a range violation, not a shape
/// violation.
#[must_use]
pub fn parse_import_payload(
    preview_id: &str,
    entry_ids: Vec<String>,
) -> Option<(String, Vec<String>)> {
    let preview_id = preview_id.trim();
    if preview_id.is_empty() {
        return None;
    }
    if entry_ids.iter().any(std::string::String::is_empty) {
        return None;
    }
    Some((preview_id.to_owned(), entry_ids))
}

/// `Value` entry point for the import payload: decodes `{previewId,
/// entryIds}` (plus an ignored `type` envelope key when present) so unknown
/// shapes nack `invalid_payload` exactly as before.
#[must_use]
pub fn parse_import_payload_value(payload: &Value) -> Option<(String, Vec<String>)> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ImportPayload {
        #[serde(default)]
        preview_id: Option<String>,
        #[serde(default)]
        entry_ids: Option<Vec<String>>,
    }
    let message: ImportPayload = serde_json::from_value(payload.clone()).ok()?;
    parse_import_payload(
        message.preview_id.as_deref().unwrap_or_default(),
        message.entry_ids?,
    )
}

/// Room/caller binding check: the record must belong to this room and this
/// caller. `Err` is the `unauthorized` event, which reveals nothing about
/// the record itself.
pub fn authorize_import(
    record: &PreviewRecord,
    room_id: &str,
    caller_id: &str,
) -> Result<(), Value> {
    if record.room_id == room_id && record.caller_id == caller_id {
        Ok(())
    } else {
        Err(error_event(UNAUTHORIZED_CODE, None))
    }
}

/// `room:error` for a missing or expired preview id.
#[must_use]
pub fn preview_not_found_event() -> Value {
    error_event(PREVIEW_NOT_FOUND_CODE, None)
}

/// `room:error` for a malformed import payload.
#[must_use]
pub fn invalid_payload_event() -> Value {
    error_event(INVALID_PAYLOAD_CODE, None)
}

// `playlist:import:result` event for one import run.
//
/// @channel /api/ws
/// Receive a playlist import result.
/// The items an earlier playlist:import expanded to, with per-entry issues.
/// @tag playlist
/// @receive ImportResult: $ImportResultMessage
/// @openapi message ImportResult
/// name: playlist:import:result
#[must_use]
pub fn import_result_event(outcome: &ImportOutcome) -> Value {
    serde_json::to_value(ImportResultMessage::new(
        outcome
            .added
            .iter()
            .map(|item| AddedItemView {
                entry_id: item.entry_id.clone(),
                item_id: item.item_id.clone(),
            })
            .collect(),
        outcome
            .skipped
            .iter()
            .map(|issue| EntryIssueView {
                entry_id: issue.entry_id.clone(),
                reason: issue.reason.clone(),
            })
            .collect(),
        outcome
            .failed
            .iter()
            .map(|issue| EntryIssueView {
                entry_id: issue.entry_id.clone(),
                reason: issue.reason.clone(),
            })
            .collect(),
    ))
    .unwrap_or(Value::Null)
}

/// Run the import against `state`: each requested entry is added (with
/// `ingestStatus: resolving`, no resolver run) or reported on its own, in
/// request order. Added items carry `importedFromPlaylistId` both on the
/// item and in their `playlist.add` log detail.
pub fn import_entries(
    state: &mut RoomState,
    record: &PreviewRecord,
    entry_ids: &[String],
    ctx: &PlaylistCtx<'_>,
    dns: &dyn DnsLookup,
    allow: &AllowList,
) -> ImportOutcome {
    let mut outcome = ImportOutcome::default();
    let mut seen: HashSet<String> = state
        .playlist
        .iter()
        .map(|item| canonical_video_url(&item.source_url))
        .filter(|url| !url.is_empty())
        .collect();
    let by_id: HashMap<&str, &crate::playlist::preview::PreviewEntry> = record
        .entries
        .iter()
        .map(|entry| (entry.entry_id.as_str(), entry))
        .collect();
    let cap = usize::try_from(ctx.playlist_limit.max(1)).unwrap_or(1);
    for entry_id in entry_ids {
        let Some(entry) = by_id.get(entry_id.as_str()) else {
            outcome.skipped.push(EntryIssue {
                entry_id: entry_id.clone(),
                reason: UNKNOWN_ENTRY_REASON.to_owned(),
            });
            continue;
        };
        let canonical = canonical_video_url(&entry.url);
        // Duplicate of a live playlist item or of an earlier entry in this
        // import (re-checked now: the playlist may have grown since the
        // preview, and `seen` already holds every entry processed so far).
        if !canonical.is_empty() && seen.contains(&canonical) {
            outcome.skipped.push(EntryIssue {
                entry_id: entry_id.clone(),
                reason: DUPLICATE_REASON.to_owned(),
            });
            continue;
        }
        if !canonical.is_empty() {
            seen.insert(canonical.clone());
        }
        // Free slots are checked per entry: the rest of the request spills
        // over the limit instead of failing the import.
        if state.playlist.len() >= cap {
            outcome.skipped.push(EntryIssue {
                entry_id: entry_id.clone(),
                reason: PLAYLIST_LIMIT_CODE.to_owned(),
            });
            continue;
        }
        if let Some(reason) = &entry.unavailable {
            outcome.failed.push(EntryIssue {
                entry_id: entry_id.clone(),
                reason: reason.clone(),
            });
            continue;
        }
        match add_resolving(state, &entry.url, Some(&entry.title), ctx, dns, allow) {
            Ok(item_id) => {
                if let Some(item) = state.playlist.iter_mut().find(|item| item.id == item_id) {
                    item.extra.insert(
                        "importedFromPlaylistId".to_owned(),
                        json!(record.preview_id),
                    );
                    item.extra.insert("isLive".to_owned(), json!(entry.is_live));
                }
                // The push above is the one log entry for this item; stamp
                // the preview id onto its detail (still a single entry).
                if let Some(last) = state.action_log.last_mut()
                    && let Some(detail) = last.detail.as_mut()
                    && let Some(detail) = detail.as_object_mut()
                {
                    detail.insert(
                        "importedFromPlaylistId".to_owned(),
                        json!(record.preview_id),
                    );
                }
                outcome.added.push(AddedItem {
                    entry_id: entry_id.clone(),
                    item_id,
                });
            }
            Err(PlaylistCmdError::Limit) => outcome.skipped.push(EntryIssue {
                entry_id: entry_id.clone(),
                reason: PLAYLIST_LIMIT_CODE.to_owned(),
            }),
            Err(PlaylistCmdError::Ssrf(reason)) => outcome.failed.push(EntryIssue {
                entry_id: entry_id.clone(),
                reason,
            }),
            Err(other) => outcome.failed.push(EntryIssue {
                entry_id: entry_id.clone(),
                reason: other.code().to_owned(),
            }),
        }
    }
    outcome
}
