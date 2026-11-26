//! The room-columns migration on a database that holds rooms written before
//! it. The database is seeded at the schema the migration starts from, the
//! rest of the migrations run, and every converted field is checked in SQL
//! and through the merged read the server uses. The same checks run on
//! SQLite (always) and on a scratch Postgres database when
//! `BAKAWATCH_TEST_POSTGRES_URL` is set (SKIP otherwise).

use bakawatch_schema::room::{Role, SponsorBlockSettings, SponsorMode};
use bakawatch_store::Store;
use bakawatch_store::sql::SqlStore;
use bakawatch_store::test_helpers::{live_valkey, postgres_test_base_url, sqlite_test_url};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, QueryResult, Statement};
use serde_json::json;

const LOCAL_UUID: &str = "550e8400-e29b-41d4-a716-446655440000";

/// The lounge record as the previous schema wrote it: every field the
/// migration must carry over, plus resolver output it must drop.
fn lounge_state_json() -> String {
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
fn bare_state_json() -> String {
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
async fn seed(db: &DatabaseConnection) {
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

async fn query_one(db: &DatabaseConnection, backend: DbBackend, sql: &str) -> QueryResult {
    db.query_one_raw(Statement::from_string(backend, sql))
        .await
        .expect("query")
        .expect("row")
}

async fn query_all(db: &DatabaseConnection, backend: DbBackend, sql: &str) -> Vec<QueryResult> {
    db.query_all_raw(Statement::from_string(backend, sql))
        .await
        .expect("query")
}

async fn count(db: &DatabaseConnection, backend: DbBackend, sql: &str) -> i64 {
    query_one(db, backend, sql)
        .await
        .try_get("", "n")
        .expect("count")
}

/// The pre-migration schema (two migrations) with its rows seeded, then the
/// migrations run to the head on the same database.
async fn migrate_from_seeded(url: &str) {
    let before = bakawatch_store::sql::migrate_steps(url, Some(2))
        .await
        .expect("pre-room-columns schema");
    seed(&before).await;
    drop(before);
    bakawatch_store::sql::migrate_steps(url, None)
        .await
        .expect("migration to head");
}

/// Every schema and row check of the migration, on `url`'s backend.
async fn check_migrated(url: &str, backend: DbBackend) {
    let db = bakawatch_store::sql::migrate_steps(url, None)
        .await
        .expect("open");
    check_room_columns(&db, backend).await;
    check_children(&db, backend).await;
    check_schema_and_identities(&db, backend).await;
    check_merged_read(url).await;
}

#[allow(
    clippy::cognitive_complexity,
    reason = "a table of field assertions; one failing field is named by its assert message"
)]
async fn check_room_columns(db: &DatabaseConnection, backend: DbBackend) {
    let room = query_one(db, backend, "SELECT * FROM rooms WHERE slug = 'lounge'").await;
    let text = |name: &str| room.try_get::<String>("", name).expect(name);
    let opt_text = |name: &str| room.try_get::<Option<String>>("", name).expect(name);
    let int = |name: &str| room.try_get::<i64>("", name).expect(name);
    let opt_int = |name: &str| room.try_get::<Option<i64>>("", name).expect(name);
    assert_eq!(text("owner_id"), "u-owner");
    assert_eq!(text("owner_kind"), "user");
    assert_eq!(int("owner_updated_at"), 1_700_000_000_000);
    assert_eq!(text("creator_id"), "u-owner");
    assert_eq!(text("creator_kind"), "user");
    assert_eq!(
        room.try_get::<Option<bool>>("", "youtube_iframe")
            .expect("iframe"),
        Some(true)
    );
    let sponsor: SponsorBlockSettings =
        serde_json::from_str(&opt_text("sponsor_block").expect("sponsor json"))
            .expect("sponsor parses");
    assert!(sponsor.enabled);
    assert_eq!(sponsor.categories.get("sponsor"), Some(&SponsorMode::Skip));
    assert_eq!(opt_text("display_name").as_deref(), Some("Lounge"));
    assert!(room.try_get::<bool>("", "permanent").expect("permanent"));
    assert_eq!(opt_int("empty_since_ms"), None);
    assert!(
        room.try_get::<bool>("", "join_password_enabled")
            .expect("pw enabled")
    );
    assert_eq!(opt_int("join_password_updated_at"), Some(1_700_000_100_000));
    assert_eq!(
        opt_text("join_password_hash").as_deref(),
        Some("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA")
    );
    assert_eq!(opt_text("join_password_salt").as_deref(), Some("c2FsdA"));
    assert_eq!(int("admission_version"), 3);
    assert_eq!(text("default_join_role"), "moderator");
    assert_eq!(int("structural_revision"), 7);
    assert_eq!(int("revision"), 9, "the durable fence is kept, not reset");
    assert_eq!(int("created_at"), 1_700_000_000_000);
    assert_eq!(int("updated_at"), 1_700_000_200_000);

    let bare = query_one(db, backend, "SELECT * FROM rooms WHERE slug = 'bare'").await;
    assert_eq!(
        bare.try_get::<String>("", "owner_kind").expect("kind"),
        "anonymous"
    );
    assert_eq!(
        bare.try_get::<Option<i64>>("", "empty_since_ms")
            .expect("empty"),
        Some(1_700_000_400_000)
    );
    assert_eq!(
        bare.try_get::<Option<bool>>("", "youtube_iframe")
            .expect("iframe"),
        None
    );
    assert_eq!(
        bare.try_get::<String>("", "default_join_role")
            .expect("role"),
        "guest"
    );
}

#[allow(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    reason = "a table of field assertions; one failing field is named by its assert message"
)]
async fn check_children(db: &DatabaseConnection, backend: DbBackend) {
    assert_eq!(
        count(
            db,
            backend,
            "SELECT COUNT(*) AS n FROM room_roles WHERE slug = 'lounge'"
        )
        .await,
        2
    );
    let mod_role: String = query_one(
        db,
        backend,
        "SELECT role FROM room_roles WHERE slug = 'lounge' AND user_id = 'u-mod'",
    )
    .await
    .try_get("", "role")
    .expect("role");
    assert_eq!(mod_role, "moderator");

    let items = query_all(
        db,
        backend,
        "SELECT * FROM playlist_items WHERE slug = 'lounge' ORDER BY position",
    )
    .await;
    let item_ids: Vec<String> = items
        .iter()
        .map(|row| row.try_get("", "item_id").expect("item id"))
        .collect();
    assert_eq!(item_ids, ["item-1", "item-2", "item-3"]);
    let first = &items[0];
    assert_eq!(
        first
            .try_get::<Option<f64>>("", "duration_seconds")
            .expect("secs"),
        Some(9.5)
    );
    assert_eq!(
        first
            .try_get::<Option<String>>("", "thumbnail_url")
            .expect("thumb")
            .as_deref(),
        Some("/api/thumbnails/abc")
    );
    assert_eq!(
        first
            .try_get::<Option<String>>("", "author")
            .expect("author")
            .as_deref(),
        Some("Chan")
    );
    let local = &items[1];
    assert_eq!(
        local
            .try_get::<Option<String>>("", "local_media_id")
            .expect("local id")
            .as_deref(),
        Some(LOCAL_UUID)
    );
    assert_eq!(
        local
            .try_get::<Option<i64>>("", "local_size_bytes")
            .expect("size"),
        Some(1024)
    );
    assert_eq!(
        local.try_get::<Option<f64>>("", "duration_ms").expect("ms"),
        Some(12000.0)
    );
    assert_eq!(
        local
            .try_get::<Option<String>>("", "imported_from_playlist_id")
            .expect("import")
            .as_deref(),
        Some("prev-1")
    );

    assert_eq!(
        count(
            db,
            backend,
            "SELECT COUNT(*) AS n FROM playlist_item_chapters WHERE slug = 'lounge' AND item_id = 'item-1'",
        )
        .await,
        2
    );
    let second_title: String = query_one(
        db,
        backend,
        "SELECT title FROM playlist_item_chapters WHERE slug = 'lounge' AND item_id = 'item-1' AND ord = 1",
    )
    .await
    .try_get("", "title")
    .expect("title");
    assert_eq!(second_title, "Main");
    assert_eq!(
        count(
            db,
            backend,
            "SELECT COUNT(*) AS n FROM playlist_item_sponsor_segments WHERE slug = 'lounge'",
        )
        .await,
        1
    );
    assert_eq!(
        count(
            db,
            backend,
            "SELECT COUNT(*) AS n FROM playlist_items WHERE slug = 'bare'"
        )
        .await,
        0
    );
}

/// The dropped column, the identity rebuild, and (on SQLite, where the
/// pragma is per connection) the enforced foreign keys.
async fn check_schema_and_identities(db: &DatabaseConnection, backend: DbBackend) {
    if backend == DbBackend::Sqlite {
        let columns = query_all(db, backend, "PRAGMA table_info(rooms)").await;
        let names: Vec<String> = columns
            .iter()
            .map(|row| row.try_get("", "name").expect("name"))
            .collect();
        assert!(
            !names.iter().any(|name| name == "state_json"),
            "state_json still present: {names:?}"
        );
        let fk_violations = query_all(db, backend, "PRAGMA foreign_key_check").await;
        assert!(
            fk_violations.is_empty(),
            "foreign key violations after migration"
        );
        let fk_on = query_one(db, backend, "PRAGMA foreign_keys")
            .await
            .try_get::<i64>("", "foreign_keys")
            .expect("pragma");
        assert_eq!(fk_on, 1, "foreign keys enforced on the migrated connection");
    } else {
        let left: i64 = count(
            db,
            backend,
            "SELECT COUNT(*) AS n FROM information_schema.columns WHERE table_name = 'rooms' AND column_name = 'state_json'",
        )
        .await;
        assert_eq!(left, 0, "state_json still present");
    }
    assert_eq!(
        count(db, backend, "SELECT COUNT(*) AS n FROM identities").await,
        1
    );
    let kept: String = query_one(db, backend, "SELECT uid FROM identities")
        .await
        .try_get("", "uid")
        .expect("uid");
    assert_eq!(
        kept, "u-owner",
        "the orphan identity is dropped, the linked one kept"
    );
}

/// The merged read the server uses, with the migrated rows and a live Valkey:
/// resolver fields start pending, and no resolved key is written.
#[allow(
    clippy::cognitive_complexity,
    reason = "a table of field assertions; one failing field is named by its assert message"
)]
async fn check_merged_read(url: &str) {
    let valkey = live_valkey().await;
    let sql = SqlStore::connect(url, valkey.store.clone())
        .await
        .expect("connect");
    let store = Store::from_parts(valkey.store.clone(), sql);
    let room = store
        .rooms
        .find_room("lounge")
        .await
        .expect("read")
        .expect("room");
    assert_eq!(room.owner_id, "u-owner");
    assert_eq!(room.display_name.as_deref(), Some("Lounge"));
    assert!(room.permanent);
    assert_eq!(room.youtube_iframe, Some(true));
    assert_eq!(room.created_at, 1_700_000_000_000);
    assert_eq!(room.updated_at, 1_700_000_200_000);
    assert_eq!(room.structural_revision, 7);
    assert_eq!(room.room_security.admission_version, 3);
    assert_eq!(room.room_security.default_join_role, Role::Moderator);
    assert_eq!(room.participants["u-mod"].role, Role::Moderator);
    assert_eq!(room.participants["u-owner"].role, Role::Owner);

    let first = &room.playlist[0];
    assert_eq!(first.name, "First");
    assert_eq!(first.duration_seconds, Some(9.5));
    assert_eq!(first.author.as_deref(), Some("Chan"));
    assert_eq!(first.chapters.len(), 2);
    assert_eq!(first.sponsor_segments.len(), 1);
    assert_eq!(
        first.ingest_status, "resolving",
        "resolver output is not carried over"
    );
    assert!(first.playable_url.is_empty());
    assert!(first.media_streams.is_empty());
    assert!(
        first.is_lazy_remote(),
        "a migrated remote item resolves on first play"
    );

    let local = &room.playlist[1];
    assert_eq!(local.local_media_id.as_deref(), Some(LOCAL_UUID));
    assert_eq!(local.local_size_bytes, Some(1024));
    assert_eq!(local.imported_from_playlist_id.as_deref(), Some("prev-1"));
    assert_eq!(
        local.ingest_status, "resolving",
        "waits for its provider's ready"
    );
    assert_eq!(local.playback_mode, "relay");

    let broken = &room.playlist[2];
    assert_eq!(broken.ingest_status, "resolving");
    assert_eq!(broken.ingest_error, None);
    assert!(broken.is_lazy_remote());

    for item in &room.playlist {
        let key = bakawatch_store::valkey::keys::room_resolved("lounge", &item.id);
        assert!(!valkey.kv.has_key(&key).await, "migration wrote {key}");
    }
}

#[tokio::test]
async fn sqlite_migration_converts_every_room_and_drops_state_json() {
    let dir = tempfile::tempdir().expect("tempdir");
    let url = sqlite_test_url(&dir.path().join("migrate.db"));
    migrate_from_seeded(&url).await;
    check_migrated(&url, DbBackend::Sqlite).await;
}

#[tokio::test]
async fn postgres_migration_converts_every_room_and_drops_state_json() {
    let Some(base) = postgres_test_base_url() else {
        eprintln!("SKIP: BAKAWATCH_TEST_POSTGRES_URL unset");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!("bw_migrate_{}_{nanos:x}", std::process::id());
    let url = bakawatch_store::test_helpers::postgres_scratch_url(&base, &name)
        .await
        .expect("scratch database");
    migrate_from_seeded(&url).await;
    check_migrated(&url, DbBackend::Postgres).await;
    bakawatch_store::test_helpers::drop_postgres_scratch(&base, &name).await;
}
