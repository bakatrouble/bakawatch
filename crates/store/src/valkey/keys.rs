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

/// `room:{id}:identity` — HASH userId → secret hash, no TTL.
#[must_use]
pub fn room_identity(room_id: &str) -> String {
    format!("room:{room_id}:identity")
}

/// `room:{id}:presence` — HASH userId → patch + clocks, ephemeral.
#[must_use]
pub fn room_presence(room_id: &str) -> String {
    format!("room:{room_id}:presence")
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

/// `user:{uid}` — account HASH, no TTL.
#[must_use]
pub fn user(uid: &str) -> String {
    format!("user:{uid}")
}

/// `user:index` — SET of every account uid, maintained by the account-claim
/// Lua scripts (`accounts.rs`, `oidc_identity.rs`). The admin user listing
/// reads this instead of `SCAN user:name:*`. Accounts created before this
/// set existed have no member (backfill gap).
#[must_use]
pub fn user_index() -> &'static str {
    "user:index"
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

/// Prefix of the `user:name:{lowercase}` claim keys.
pub const USER_NAME_PREFIX: &str = "user:name:";

/// `user:name:{lowercase}` — username → uid; the name is lowercased here so
/// lookups stay case-insensitive.
#[must_use]
pub fn user_name(name: &str) -> String {
    format!("{USER_NAME_PREFIX}{}", name.to_lowercase())
}

/// `user:{uid}:identities` — SET of linked login methods, no TTL.
#[must_use]
pub fn user_identities(uid: &str) -> String {
    format!("user:{uid}:identities")
}

/// `user:{uid}:oidc` — reverse index: SET of `user:identity:{provider}:{sub}`
/// keys linked to this uid, maintained atomically by the link/unlink Lua
/// scripts (and the account-delete cleanup) so unlink needs no keyspace
/// SCAN. No TTL.
#[must_use]
pub fn user_oidc_index(uid: &str) -> String {
    format!("user:{uid}:oidc")
}

/// `audit:admin` — LIST of admin action JSON entries, no TTL.
#[must_use]
pub fn audit_admin() -> &'static str {
    "audit:admin"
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

/// `media:ytdlp:neg:{hash}` — negative failure cache, 60 s TTL (N02).
/// Failures land here; successes never do (the crate caches those).
#[must_use]
pub fn ytdlp_neg(hash: &str) -> String {
    format!("media:ytdlp:neg:{hash}")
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

/// `rate:{key}` — HTTP rate-limit token bucket, 5-min stale TTL.
#[must_use]
pub fn rate_limit(key: &str) -> String {
    format!("rate:{key}")
}

/// `app:alive` — 15 s liveness heartbeat.
#[must_use]
pub fn app_alive() -> &'static str {
    "app:alive"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_and_user_keys_match_plan_section_4() {
        assert_eq!(room_state("abc"), "room:abc:state");
        assert_eq!(room_identity("abc"), "room:abc:identity");
        assert_eq!(room_presence("abc"), "room:abc:presence");
        assert_eq!(room_index(), "room:index");
        assert_eq!(room_pending_prunes(), "room:pending-prunes");
        assert_eq!(user("u1"), "user:u1");
        assert_eq!(user_index(), "user:index");
        assert_eq!(user_rooms("u1"), "user:u1:rooms");
    }

    #[test]
    fn user_identity_and_session_keys_match_plan_section_4() {
        assert_eq!(user_name("Alice"), "user:name:alice");
        assert_eq!(user_name("ALICE"), "user:name:alice");
        assert_eq!(user_identities("u1"), "user:u1:identities");
        assert_eq!(user_oidc_index("u1"), "user:u1:oidc");
        assert_eq!(user_sessions("u1"), "user:u1:sessions");
        assert_eq!(session_record("abc"), "session:abc");
        assert_eq!(audit_admin(), "audit:admin");
    }

    #[test]
    fn viewer_and_playlist_keys_match_plan_section_4() {
        assert_eq!(viewer_capability("r1", "u1"), "viewer:r1:u1");
        assert_eq!(viewer_room_members("r1"), "viewer:r1:members");
        assert_eq!(playlist_preview("p1"), "playlist:preview:p1");
        assert_eq!(playlist_room_previews("r1"), "playlist:room:r1:previews");
    }

    #[test]
    fn media_proxy_and_auth_keys_match_plan_section_4() {
        assert_eq!(media_proxy("tok"), "media:proxy:tok");
        assert_eq!(
            media_proxy_by_url("deadbeef"),
            "media:proxy:by-url:deadbeef"
        );
        assert_eq!(auth_fail_ip("1.2.3.4"), "auth:fail:ip:1.2.3.4");
        assert_eq!(auth_fail_user("alice"), "auth:fail:user:alice");
    }

    #[test]
    fn ytdlp_and_local_media_keys_match_plan_section_4() {
        assert_eq!(ytdlp_lock("h1"), "media:ytdlp:lock:h1");
        assert_eq!(ytdlp_neg("h1"), "media:ytdlp:neg:h1");
        assert_eq!(
            ytdlp_resolve_lease("r1", "i1"),
            "media:ytdlp:resolve-lease:r1:i1"
        );
        assert_eq!(ytdlp_pending_resolves(), "media:ytdlp:pending-resolves");
        assert_eq!(local_media("m1"), "media:local:m1");
        assert_eq!(
            local_media_block("m1", 262_144),
            "media:local:block:m1:262144"
        );
    }

    #[test]
    fn local_media_index_and_rate_keys_match_plan_section_4() {
        assert_eq!(local_media_blocks("m1"), "media:local:blocks:m1");
        assert_eq!(
            local_media_room_owner("r1", "u1"),
            "media:local:room:r1:owner:u1"
        );
        assert_eq!(local_media_room_ids("r1"), "media:local:room:r1:ids");
        assert_eq!(rate_limit("proxy:1.2.3.4"), "rate:proxy:1.2.3.4");
        assert_eq!(app_alive(), "app:alive");
    }

    #[test]
    fn builders_do_not_collide_across_families() {
        // Spot-check that distinct families produce distinct keys.
        let varied = [
            room_state("x"),
            room_identity("x"),
            room_presence("x"),
            room_index().to_owned(),
            room_pending_prunes().to_owned(),
            user("x"),
            user_index().to_owned(),
            user_rooms("x"),
            user_name("x"),
            user_identities("x"),
            audit_admin().to_owned(),
            viewer_capability("x", "y"),
            playlist_preview("x"),
            media_proxy("x"),
            local_media("x"),
            rate_limit("x"),
            app_alive().to_owned(),
        ];
        let mut sorted: Vec<String> = varied.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), varied.len());
    }
}
