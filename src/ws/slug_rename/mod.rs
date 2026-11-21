//! Room slug upgrade over WS (SYNC-161): `room:slug:set {slug}`.
//!
//! Only the signed-in room owner may send it: the dispatch gate restricts
//! the type to owners ([`crate::realtime::gate`], owner-only class), and
//! this handler additionally requires a session-account caller — anonymous
//! owners and non-owners nack `unauthorized`. The new slug validates with
//! the custom-slug rules (`slug_invalid`) and must be free
//! (case-insensitive, `slug_taken`); refusals change nothing. Success moves
//! the room to the new slug, marks it permanent, frees the old slug, and
//! fans out `room:snapshot` (carrying the new `roomId`) plus
//! `room:admission:changed` to the *new* room id; the sender's membership
//! follows the move, and a ticker starts for the new id. Other members stay
//! in the old room and rejoin at the new slug (the old id stops resolving).
//!
//! Storage moves in one step per backend: the Valkey Lua script
//! ([`crate::storage::RENAME_ROOM_SCRIPT`]) moves the state key and every
//! per-room key family atomically, and the SQL row moves in one
//! transaction. The SQL rename runs first so a taken slug refuses before
//! Valkey moves; a Valkey refusal afterwards rolls the SQL row back.

use serde_json::Value;
use tokio::sync::mpsc;

use super::{
    FanoutEvent, RoomBackend, WsState,
    inbound::{InboundEnvelope, SocketState, decode_envelope},
    ticker,
};
use crate::realtime::admission::Caller;
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::s2c::admission_changed_event;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::slugs::normalize_custom_slug;
use crate::realtime::state::{OwnerKind, Role, RoomState};
use crate::storage::{RenameOutcome, RoomRegistry};
use crate::ws::schema::c2s_room::RoomSlugSetMessage;

/// `room:error` code when the new slug is already claimed.
const SLUG_TAKEN_CODE: &str = "slug_taken";
/// `room:error` code when the new slug fails the custom-slug rules.
const SLUG_INVALID_CODE: &str = "slug_invalid";

async fn nack(out_tx: &mpsc::Sender<axum::extract::ws::Message>, code: &str) -> bool {
    use axum::extract::ws::Message;
    out_tx
        .try_send(Message::Text(error_event(code, None).to_string().into()))
        .is_ok()
}

/// Fan out the post-move snapshot plus the admission notice on the new room
/// id. The admission version does not move (this is not an admission
/// change); the notice still goes out so the in-flight send resolves, like
/// the display-name change.
fn publish_moved(state: &WsState, moved: &RoomState) {
    state.fanout().publish(FanoutEvent::room(
        &moved.room_id,
        build_snapshot_value(moved, state.serve_config().youtube_iframe_default),
    ));
    state.fanout().publish(FanoutEvent::room(
        &moved.room_id,
        admission_changed_event(moved),
    ));
}

/// Move the sender's membership to the new room id and start its ticker;
/// the old room's cache entry is dropped.
async fn follow_move(state: &WsState, sock: &mut SocketState, old: &str, new: &str) {
    sock.rooms.remove(old);
    sock.rooms.insert(new.to_owned());
    state.registry().leave(old, sock.id).await;
    state.registry().join(new, sock.id).await;
    state.room_cache().evict(old).await;
    ticker::ensure_started(new, state.clone());
}

/// Roll the SQL row back after Valkey refused a move that SQL already
/// applied: best-effort, warned when it fails.
async fn rollback_sql(
    meta: Option<&crate::storage::sql::SqlStore>,
    new: &str,
    room: &str,
    now: i64,
    sql_moved: bool,
) {
    if let Some(meta) = meta
        && sql_moved
        && let Err(err) = meta.rename_room(new, room, now).await
    {
        tracing::warn!(
            room = %crate::telemetry::redact("roomId", room),
            error = ?err,
            "slug upgrade rollback failed; registry row points at the new slug"
        );
    }
}

/// Run a `room:slug:set` command: check the signed-in owner, move the room
/// across both backends, and fan out `room:snapshot` +
/// `room:admission:changed` on the new id.
pub async fn handle_room_slug_set(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    let room = envelope
        .fields
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let Some(room) = room else {
        return nack(out_tx, "invalid_payload").await;
    };
    // Defense in depth: the dispatch gate already restricts this type to
    // owners, but the handler re-checks the role and additionally requires
    // a session-account caller — anonymous owners cannot upgrade.
    if sock.role != Role::Owner {
        return nack(out_tx, crate::realtime::gate::UNAUTHORIZED_CODE).await;
    }
    let Some(Caller::Account { user_id, .. }) = sock.caller.as_ref() else {
        return nack(out_tx, crate::realtime::gate::UNAUTHORIZED_CODE).await;
    };
    let user_id = user_id.clone();
    // Decode through the C2S struct: a missing, blank, or wrongly typed
    // `slug` nacks `invalid_payload`, like the earlier field read did.
    let msg: RoomSlugSetMessage = match decode_envelope(envelope) {
        Ok(msg) => msg,
        Err(_) => return nack(out_tx, "invalid_payload").await,
    };
    let slug = msg.slug;
    if slug.trim().is_empty() {
        return nack(out_tx, "invalid_payload").await;
    }
    let new = match normalize_custom_slug(&slug) {
        Ok(new) => new,
        Err(_) => return nack(out_tx, SLUG_INVALID_CODE).await,
    };
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(saved) = guard.rooms.get(&room) else {
                return nack(out_tx, "room_not_found").await;
            };
            if saved.owner_kind != OwnerKind::User || saved.owner_id != user_id {
                return nack(out_tx, crate::realtime::gate::UNAUTHORIZED_CODE).await;
            }
            if new == room {
                let moved = saved.clone();
                publish_moved(state, &moved);
                guard.commit_fake_write(&room);
                return true;
            }
            if guard.rooms.contains_key(&new) {
                return nack(out_tx, SLUG_TAKEN_CODE).await;
            }
            let mut moved = guard.rooms.remove(&room).expect("room exists");
            moved.room_id = new.clone();
            moved.permanent = true;
            moved.updated_at = crate::realtime::state::now_ms();
            moved.revision = moved.revision.saturating_add(1);
            guard.rooms.insert(new.clone(), moved.clone());
            guard.commit_fake_write(&new);
            publish_moved(state, &moved);
            follow_move(state, sock, &room, &new).await;
            true
        }
        RoomBackend::Live(store) => {
            let saved = match store.get_room_state(&room).await {
                Ok(Some(saved)) => saved,
                Ok(None) => return nack(out_tx, "room_not_found").await,
                Err(_) => return nack(out_tx, "internal").await,
            };
            if saved.owner_kind != OwnerKind::User || saved.owner_id != user_id {
                return nack(out_tx, crate::realtime::gate::UNAUTHORIZED_CODE).await;
            }
            if new == room {
                publish_moved(state, &saved);
                return true;
            }
            let now = crate::realtime::state::now_ms();
            // The SQL row moves first: a taken slug refuses before Valkey
            // moves anything. A missing SQL row is fine (pre-registry
            // rooms) — Valkey stays canonical.
            let mut sql_moved = false;
            if let Some(meta) = state.meta() {
                match meta.rename_room(&room, &new, now).await {
                    Ok(RenameOutcome::Renamed(_)) => sql_moved = true,
                    Ok(RenameOutcome::Taken) => return nack(out_tx, SLUG_TAKEN_CODE).await,
                    Ok(RenameOutcome::NotFound) => {}
                    Err(_) => return nack(out_tx, "internal").await,
                }
            }
            // Roll the SQL row back when Valkey refuses after it moved.
            match store.rename_room(&room, &new, now).await {
                Ok(RenameOutcome::Renamed(moved)) => {
                    publish_moved(state, &moved);
                    follow_move(state, sock, &room, &new).await;
                    true
                }
                Ok(RenameOutcome::Taken) => {
                    rollback_sql(state.meta(), &new, &room, now, sql_moved).await;
                    nack(out_tx, SLUG_TAKEN_CODE).await
                }
                Ok(RenameOutcome::NotFound) => {
                    rollback_sql(state.meta(), &new, &room, now, sql_moved).await;
                    nack(out_tx, "room_not_found").await
                }
                Err(_) => {
                    rollback_sql(state.meta(), &new, &room, now, sql_moved).await;
                    nack(out_tx, "internal").await
                }
            }
        }
        RoomBackend::Disabled => nack(out_tx, "internal").await,
    }
}

#[cfg(test)]
mod tests;
