//! Checks on the converted `rooms` columns and the child tables.

use super::fixtures::LOCAL_UUID;
use super::queries::{count, query_all, query_one};
use bakawatch_schema::room::{SponsorBlockSettings, SponsorMode};
use sea_orm::{DatabaseConnection, DbBackend};

#[allow(
    clippy::cognitive_complexity,
    reason = "a table of field assertions; one failing field is named by its assert message"
)]
pub(super) async fn check_room_columns(db: &DatabaseConnection, backend: DbBackend) {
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
