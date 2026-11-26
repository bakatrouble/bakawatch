//! Seeded `rooms` rows at the schema the migration starts from.

use sea_orm::{ConnectionTrait, DatabaseConnection};
use serde_json::json;

pub(super) const LOCAL_UUID: &str = "550e8400-e29b-41d4-a716-446655440000";

/// The lounge record as the previous schema wrote it: every field the
/// migration must carry over, plus resolver output it must drop.
pub(super) fn lounge_state_json() -> String {
    json!({
        "roomId": "lounge",
        "ownerId": "u-owner",
        "ownerKind": "user",
        "ownerUpdatedAt": 1_700_000_000_000_i64,
        "creator": {"id": "u-owner", "kind": "user"},
        "youtubeIframe": true,
        "sponsorBlock": {"enabled": true, "categories": {"sponsor": "skip"}},
        "displayName": "Lounge",
        "permanent": true,
        "playlist": [
            {
                "id": "item-1", "name": "First", "sourceKind": "remote_url",
                "playbackMode": "direct", "sourceUrl": "https://cdn.example/a.mp4",
                "playableUrl": "https://cdn.example/a.mp4", "ingestStatus": "ready",
                "chapters": [
                    {"startMs": 0, "endMs": 5000, "title": "Intro"},
                    {"startMs": 5000, "endMs": 9000, "title": "Main"}
                ],
                "sponsorSegments": [
                    {"startMs": 1000, "endMs": 2000, "category": "sponsor", "actionType": "skip"}
                ],
                "durationSeconds": 9.5, "thumbnailUrl": "/api/thumbnails/abc",
                "author": "Chan", "isLive": false,
                "mediaStreams": [{"id": "auto", "src": "https://cdn.example/a.mp4",
                    "height": null, "label": "Auto", "codecs": null, "adaptive": false}]
            },
            {
                "id": "item-2", "name": "Local", "sourceKind": "local_file",
                "playbackMode": "relay", "sourceUrl": "", "playableUrl": "/api/media/local/x",
                "ingestStatus": "ready", "localMediaId": LOCAL_UUID,
                "localMimeType": "video/mp4", "localOriginUserId": "u-owner",
                "localSizeBytes": 1024, "durationMs": 12000.0,
                "importedFromPlaylistId": "prev-1"
            },
            {
                "id": "item-3", "name": "Broken", "sourceKind": "remote_url",
                "playbackMode": "", "sourceUrl": "https://cdn.example/x.mp4",
                "playableUrl": "", "ingestStatus": "error", "ingestError": "boom",
                "error": "legacy"
            }
        ],
        "roles": {"u-owner": "owner", "u-mod": "moderator"},
        "roomSecurity": {
            "joinPasswordEnabled": true,
            "joinPasswordUpdatedAt": 1_700_000_100_000_i64,
            "admissionVersion": 3,
            "defaultJoinRole": "moderator",
            "joinPasswordHash": "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA",
            "joinPasswordSalt": "c2FsdA"
        },
        "structuralRevision": 7,
        "updatedAt": 1_700_000_200_000_i64,
        "generation": 4,
        "revision": 9
    })
    .to_string()
}

/// A second room with no optional fields: no password, no playlist, no roles.
pub(super) fn bare_state_json() -> String {
    json!({
        "roomId": "bare",
        "ownerId": "anon-browser",
        "ownerKind": "anonymous",
        "ownerUpdatedAt": 1_700_000_300_000_i64,
        "creator": {"id": "anon-browser", "kind": "anonymous"},
        "playlist": [],
        "roomSecurity": {"admissionVersion": 1, "defaultJoinRole": "guest"},
        "structuralRevision": 1,
        "updatedAt": 1_700_000_300_000_i64
    })
    .to_string()
}

/// Seed the pre-migration rows. Accounts and identities first (one identity
/// is an orphan that the migration must drop), then the rooms with their
/// `state_json` as written before the migration.
pub(super) async fn seed(db: &DatabaseConnection) {
    let statements = [
        "INSERT INTO accounts (uid, username, username_lower, display_name, password_hash, site_role, disabled, created_at) \
         VALUES ('u-owner', 'Owner', 'owner', NULL, 'hash', 'user', FALSE, '1700000000')"
            .to_owned(),
        "INSERT INTO accounts (uid, username, username_lower, display_name, password_hash, site_role, disabled, created_at) \
         VALUES ('u-mod', 'Mod', 'mod', NULL, 'hash', 'user', FALSE, '1700000001')"
            .to_owned(),
        "INSERT INTO identities (provider, subject, uid, created_at) VALUES ('oidc', 'sub-1', 'u-owner', '1700000010')".to_owned(),
        "INSERT INTO identities (provider, subject, uid, created_at) VALUES ('oidc', 'sub-gone', 'ghost', '1700000011')".to_owned(),
        format!(
            "INSERT INTO rooms (slug, owner_id, owner_kind, permanent, display_name, empty_since_ms, state_json, revision, created_at, updated_at) \
             VALUES ('lounge', 'u-owner', 'user', TRUE, 'Lounge', NULL, '{}', 9, 1700000000000, 1700000200000)",
            lounge_state_json()
        ),
        format!(
            "INSERT INTO rooms (slug, owner_id, owner_kind, permanent, display_name, empty_since_ms, state_json, revision, created_at, updated_at) \
             VALUES ('bare', 'anon-browser', 'anonymous', FALSE, NULL, 1700000400000, '{}', 0, 1700000300000, 1700000300000)",
            bare_state_json()
        ),
    ];
    for sql in statements {
        db.execute_unprepared(&sql).await.expect("seed row");
    }
}
