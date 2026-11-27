//! Checks on the converted `rooms` columns and the child tables.

use std::collections::BTreeMap;

use super::fixtures::LOCAL_UUID;
use super::queries::{count, query_all, query_one};
use bakawatch_schema::room::{SponsorBlockSettings, SponsorMode};
use bakawatch_store::sql::entities::room;
use bakawatch_store::sql::entities::sponsor_block::SponsorBlockJson;
use sea_orm::{DatabaseConnection, DbBackend, EntityTrait};
use time::OffsetDateTime;

/// The instant of unix millis `ms` (the value the migration reads and writes).
pub(super) fn millis(ms: i128) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp_nanos(ms * 1_000_000).expect("in range")
}

/// Every converted room got its own fresh instance id: a version-4 uuid in
/// canonical form, distinct from the others.
pub(super) async fn check_instance_ids(db: &DatabaseConnection, backend: DbBackend) {
    let rows = query_all(
        db,
        backend,
        "SELECT slug, instance_id FROM rooms ORDER BY slug",
    )
    .await;
    let ids: Vec<String> = rows
        .iter()
        .map(|row| {
            row.try_get::<String>("", "instance_id")
                .expect("instance_id")
        })
        .collect();
    assert_eq!(ids.len(), 2, "both converted rooms are read back");
    for id in &ids {
        let bytes = id.as_bytes();
        assert_eq!(bytes.len(), 36, "instance id {id:?} is not a uuid");
        for (at, byte) in bytes.iter().enumerate() {
            let dash = matches!(at, 8 | 13 | 18 | 23);
            assert!(
                (dash && *byte == b'-') || (!dash && byte.is_ascii_hexdigit()),
                "instance id {id:?} is not canonical at {at}"
            );
        }
        assert_eq!(bytes[14], b'4', "instance id {id:?} is not version 4");
        assert_eq!(
            id.to_ascii_lowercase(),
            *id,
            "instance id {id:?} is not lowercase"
        );
    }
    assert_ne!(ids[0], ids[1], "two converted rooms share an instance id");
}

#[allow(
    clippy::cognitive_complexity,
    reason = "a table of field assertions; one failing field is named by its assert message"
)]
pub(super) async fn check_room_columns(db: &DatabaseConnection, backend: DbBackend) {
    let room = query_one(db, backend, "SELECT * FROM rooms WHERE slug = 'lounge'").await;
    let text = |name: &str| room.try_get::<String>("", name).expect(name);
    let opt_text = |name: &str| room.try_get::<Option<String>>("", name).expect(name);
    let int = |name: &str| room.try_get::<i64>("", name).expect(name);
    let at = |name: &str| room.try_get::<OffsetDateTime>("", name).expect(name);
    let opt_at = |name: &str| {
        room.try_get::<Option<OffsetDateTime>>("", name)
            .expect(name)
    };
    assert_eq!(text("creator_id"), "u-owner");
    assert_eq!(text("creator_kind"), "user");
    assert_eq!(
        room.try_get::<Option<bool>>("", "youtube_iframe")
            .expect("iframe"),
        Some(true)
    );
    // The column holds JSON, and the entity reads it back through the
    // FromJsonQueryResult type on both backends.
    let sponsor: Option<serde_json::Value> =
        room.try_get("", "sponsor_block").expect("sponsor json");
    assert_eq!(
        sponsor,
        Some(serde_json::json!({"enabled": true, "categories": {"sponsor": "skip"}}))
    );
    check_native_json(db, backend).await;
    let loaded = room::Entity::find_by_id("lounge".to_owned())
        .one(db)
        .await
        .expect("room row")
        .expect("lounge");
    assert_eq!(
        loaded.sponsor_block,
        Some(SponsorBlockJson(SponsorBlockSettings {
            enabled: true,
            categories: BTreeMap::from([("sponsor".to_owned(), SponsorMode::Skip)]),
        }))
    );
    assert_eq!(opt_text("display_name").as_deref(), Some("Lounge"));
    assert!(room.try_get::<bool>("", "permanent").expect("permanent"));
    assert_eq!(opt_at("empty_since"), None);
    assert!(
        room.try_get::<bool>("", "join_password_enabled")
            .expect("pw enabled")
    );
    assert_eq!(
        opt_at("join_password_updated_at"),
        Some(millis(1_700_000_100_000))
    );
    assert_eq!(
        opt_text("join_password_hash").as_deref(),
        Some("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA")
    );
    assert_eq!(opt_text("join_password_salt").as_deref(), Some("c2FsdA"));
    assert_eq!(int("admission_version"), 3);
    assert_eq!(text("default_join_role"), "moderator");
    assert_eq!(int("revision"), 9, "the durable fence is kept, not reset");
    assert_eq!(at("created_at"), millis(1_700_000_000_000));
    assert_eq!(at("updated_at"), millis(1_700_000_200_000));

    let bare = query_one(db, backend, "SELECT * FROM rooms WHERE slug = 'bare'").await;
    assert_eq!(
        bare.try_get::<Option<OffsetDateTime>>("", "empty_since")
            .expect("empty"),
        Some(millis(1_700_000_400_000))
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

/// The column is native JSON: `jsonb` on Postgres, a JSON-valid text value
/// on SQLite (which has no native JSON storage type).
async fn check_native_json(db: &DatabaseConnection, backend: DbBackend) {
    match backend {
        DbBackend::Postgres => {
            let kind: String = query_one(
                db,
                backend,
                "SELECT jsonb_typeof(sponsor_block) AS kind FROM rooms WHERE slug = 'lounge'",
            )
            .await
            .try_get("", "kind")
            .expect("jsonb_typeof");
            assert_eq!(kind, "object");
        }
        DbBackend::Sqlite => {
            let valid: i64 = query_one(
                db,
                backend,
                "SELECT json_valid(sponsor_block) AS ok FROM rooms WHERE slug = 'lounge'",
            )
            .await
            .try_get("", "ok")
            .expect("json_valid");
            assert_eq!(valid, 1, "the stored sponsor_block is JSON text");
        }
        _ => {}
    }
}

#[allow(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    reason = "a table of field assertions; one failing field is named by its assert message"
)]
pub(super) async fn check_children(db: &DatabaseConnection, backend: DbBackend) {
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

/// `playlist_items.source_kind` holds the camelCase spelling after the head:
/// no legacy value remains, and both new values are present (the fixture has
/// a remote item and a local one).
pub(super) async fn check_item_source_kinds(db: &DatabaseConnection, backend: DbBackend) {
    let legacy = count(
        db,
        backend,
        "SELECT COUNT(*) AS n FROM playlist_items WHERE source_kind IN ('remote_url', 'local_file')",
    )
    .await;
    assert_eq!(legacy, 0, "legacy source_kind values remain");
    let remote = count(
        db,
        backend,
        "SELECT COUNT(*) AS n FROM playlist_items WHERE source_kind = 'remoteUrl'",
    )
    .await;
    let local = count(
        db,
        backend,
        "SELECT COUNT(*) AS n FROM playlist_items WHERE source_kind = 'localFile'",
    )
    .await;
    assert!(remote > 0, "no remoteUrl item after the migration");
    assert!(local > 0, "no localFile item after the migration");
}

/// Owners are `room_roles` rows with role `owner`. The seeded owner keeps its
/// row, a room without one gets the row from its old `owner_id`, and the
/// seeded moderator row stays a moderator row.
pub(super) async fn check_owner_roles(db: &DatabaseConnection, backend: DbBackend) {
    for (slug, user, role) in [
        ("lounge", "u-owner", "owner"),
        ("bare", "anon-browser", "owner"),
        ("lounge", "u-mod", "moderator"),
    ] {
        let sql = format!(
            "SELECT COUNT(*) AS n FROM room_roles \
             WHERE slug = '{slug}' AND user_id = '{user}' AND role = '{role}'"
        );
        assert_eq!(count(db, backend, &sql).await, 1, "{slug} {user} {role}");
    }
}
