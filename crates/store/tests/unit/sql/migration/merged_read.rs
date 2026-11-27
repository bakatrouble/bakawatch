//! The merged read the server uses on a migrated room.

use super::fixtures::LOCAL_UUID;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::Role;
use bakawatch_store::Store;
use bakawatch_store::sql::SqlStore;
use bakawatch_store::test_helpers::live_valkey;

/// The merged read the server uses, with the migrated rows and a live Valkey:
/// resolver fields start pending, and no resolved key is written.
#[allow(
    clippy::cognitive_complexity,
    reason = "a table of field assertions; one failing field is named by its assert message"
)]
pub(super) async fn check_merged_read(url: &str) {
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
    assert_eq!(room.owner_ids(), ["u-owner"]);
    assert_eq!(room.display_name.as_deref(), Some("Lounge"));
    assert!(room.permanent);
    assert_eq!(room.youtube_iframe, Some(true));
    assert_eq!(room.created_at, from_unix_millis(1_700_000_000_000));
    assert_eq!(room.updated_at, from_unix_millis(1_700_000_200_000));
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
