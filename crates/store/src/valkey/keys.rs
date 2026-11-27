//! Typed Valkey key builders, one per key family.
//!
//! These are pure functions: they build key strings and perform no I/O.
//! TTLs live in [`crate::valkey`] as associated constants; builders
//! never set expiry themselves.

/// `room:{id}:state` — room JSON, no TTL.
#[must_use]
pub fn room_state(room_id: &str) -> String {
    format!("room:{room_id}:state")
}

/// `room:{id}:cas-lock` — the per-room commit lock: held for the length of one
/// room-state commit (SET NX with a short TTL, released by token). It keeps a
/// second commit from moving the fence between a durable write and the Valkey
/// write that follows it.
#[must_use]
pub fn room_cas_lock(room_id: &str) -> String {
    format!("room:{room_id}:cas-lock")
}

/// `room:{id}:resolved:{item}` — the resolver output of one playlist item
/// (JSON `ResolvedItem`), no TTL. Absent reads as the pending state. Written
/// and deleted by the room-state CAS script, moved on a slug rename, and
/// removed with its item and with the room.
#[must_use]
pub fn room_resolved(room_id: &str, item_id: &str) -> String {
    format!("room:{room_id}:resolved:{item_id}")
}

/// `room:{id}:identity` — HASH userId → secret hash, no TTL.
#[must_use]
pub fn room_identity(room_id: &str) -> String {
    format!("room:{room_id}:identity")
}

/// `room:index` — SET of room ids for slug collision checks and listing.
#[must_use]
pub fn room_index() -> &'static str {
    "room:index"
}

/// `room:pending-prunes` — ZSET, 60 s prune grace.
#[must_use]
pub fn room_pending_prunes() -> &'static str {
    "room:pending-prunes"
}

/// `user:{uid}:rooms` — SET of room ids owned by `uid` with
/// `ownerKind == user`, maintained by the room-claim Lua script
/// (`slugs.rs`) and cleared on delete (`delete_store.rs`). Anonymous-owned
/// rooms are never members, so `/api/me/rooms` reads exactly this set.
/// Rooms created before this set existed have no member (backfill gap).
#[must_use]
pub fn user_rooms(uid: &str) -> String {
    format!("user:{uid}:rooms")
}

/// `viewer:{roomId}:{userId}` — viewer capability, TTL 3600 s.
#[must_use]
pub fn viewer_capability(room_id: &str, user_id: &str) -> String {
    format!("viewer:{room_id}:{user_id}")
}

/// `viewer:{roomId}:members` — SET of user ids holding a capability in the
/// room, maintained by the capability scripts so room invalidation sweeps
/// the index instead of the keyspace. Removed with the room.
#[must_use]
pub fn viewer_room_members(room_id: &str) -> String {
    format!("viewer:{room_id}:members")
}

/// `playlist:preview:{previewId}` — playlist preview, TTL 900 s.
#[must_use]
pub fn playlist_preview(preview_id: &str) -> String {
    format!("playlist:preview:{preview_id}")
}

/// `playlist:room:{room}:previews` — SET of preview ids saved for the room,
/// maintained atomically by the preview-save Lua script so room deletion
/// needs no keyspace SCAN. No TTL (members die with the room).
#[must_use]
pub fn playlist_room_previews(room_id: &str) -> String {
    format!("playlist:room:{room_id}:previews")
}

/// `media:proxy:{token}` — proxied media entry, 7 d sliding TTL.
#[must_use]
pub fn media_proxy(token: &str) -> String {
    format!("media:proxy:{token}")
}

/// `media:proxy:by-url:{sha256(url)}` — URL → token index, 7 d sliding TTL.
/// Takes the precomputed lowercase hex SHA-256 of the URL.
#[must_use]
pub fn media_proxy_by_url(url_sha256_hex: &str) -> String {
    format!("media:proxy:by-url:{url_sha256_hex}")
}

/// `auth:fail:ip:{ip}` — per-IP failed-login counter, short TTL.
#[must_use]
pub fn auth_fail_ip(ip: &str) -> String {
    format!("auth:fail:ip:{ip}")
}

/// `auth:fail:user:{name}` — per-username failed-login counter, short TTL.
/// The name is used verbatim; callers pass the already-normalized username.
#[must_use]
pub fn auth_fail_user(name: &str) -> String {
    format!("auth:fail:user:{name}")
}

/// `media:ytdlp:lock:{hash}` — resolve lock, heartbeat TTL 10–30 s.
#[must_use]
pub fn ytdlp_lock(hash: &str) -> String {
    format!("media:ytdlp:lock:{hash}")
}

/// `media:ytdlp:resolve-lease:{room}:{item}` — in-flight resolve lease.
#[must_use]
pub fn ytdlp_resolve_lease(room_id: &str, item_id: &str) -> String {
    format!("media:ytdlp:resolve-lease:{room_id}:{item_id}")
}

/// `media:ytdlp:pending-resolves` — reclaim set for resolve leases.
#[must_use]
pub fn ytdlp_pending_resolves() -> &'static str {
    "media:ytdlp:pending-resolves"
}

/// `media:local:{id}` — local media meta, no TTL (removed with its room).
#[must_use]
pub fn local_media(id: &str) -> String {
    format!("media:local:{id}")
}

/// `media:local:block:{id}:{start}` — 256 KiB block cache, TTL 1 h.
#[must_use]
pub fn local_media_block(id: &str, start: u64) -> String {
    format!("media:local:block:{id}:{start}")
}

/// `media:local:blocks:{id}` — block index for a local media id.
#[must_use]
pub fn local_media_blocks(id: &str) -> String {
    format!("media:local:blocks:{id}")
}

/// `media:local:room:{room}:owner:{user}` — SET of a user's local media ids.
#[must_use]
pub fn local_media_room_owner(room_id: &str, user_id: &str) -> String {
    format!("media:local:room:{room_id}:owner:{user_id}")
}

/// `media:local:room:{room}:ids` — SET of every local media id of the room,
/// SADDed atomically by the same Lua scripts that write the media meta and
/// the per-user owner set, so room deletion needs no keyspace SCAN. No TTL
/// (removed with the room).
#[must_use]
pub fn local_media_room_ids(room_id: &str) -> String {
    format!("media:local:room:{room_id}:ids")
}

/// `user:{uid}:sessions` — SET of live session ids for one account.
/// Sessions are storage-owned state, and the TTL stays with the domain
/// constant.
#[must_use]
pub fn user_sessions(uid: &str) -> String {
    format!("user:{uid}:sessions")
}

/// `session:{id}` — one `tower-sessions` record (JSON, sliding ~30-day TTL).
/// Sessions are a `tower-sessions` concern; this builder keeps the format
/// in one place instead of scattered `format!` calls.
#[must_use]
pub fn session_record(id: &str) -> String {
    format!("session:{id}")
}

/// The `auth:fail:*` keys for one login attempt. The username is lowercased
/// so throttling stays case-insensitive.
#[must_use]
pub fn login_throttle_keys(client_ip: &str, username: &str) -> (String, String) {
    (
        auth_fail_ip(client_ip),
        auth_fail_user(&username.to_lowercase()),
    )
}
