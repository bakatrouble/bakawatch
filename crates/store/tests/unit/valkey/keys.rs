use bakawatch_store::valkey::keys::*;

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
