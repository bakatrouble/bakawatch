//! Fake-store tests for the room-state compare-and-set loop.
//!
//! [`room_state_update_with`] is exercised against an in-memory map with the
//! same semantics as [`Store::cas_room_state`](bakawatch_store::valkey::Store):
//! writes commit only on a revision match, so a concurrent winner forces the
//! loser to re-read and replay its mutation instead of last-writer-wins.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::json;

use bakawatch_realtime::playlist::cmd::PlaylistCtx;
use bakawatch_realtime::room::playback::apply_play;
use bakawatch_realtime::room::store::{
    ROOM_STATE_CAS_MAX_ATTEMPTS, RoomStateUpdateError, room_state_update_with,
};
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, PlaylistItem, RoomState};
use bakawatch_schema::shared::PlaybackError;
use bakawatch_store::room_state::CasOutcome;
use bakawatch_store::room_state::RoomStoreError;

/// In-memory room map with [`cas`](Fake::cas) semantics: store only on a
/// revision match. `inject` holds external writes that run inside the next
/// CAS calls, before the revision check — each one simulates a concurrent
/// winner landing between this writer's load and CAS.
#[derive(Default)]
struct Fake {
    inner: Mutex<FakeInner>,
}

/// A deferred write from a simulated concurrent winner.
type ExternalWrite = Box<dyn FnOnce(&mut RoomState) + Send>;

#[derive(Default)]
struct FakeInner {
    rooms: HashMap<String, RoomState>,
    inject: Vec<ExternalWrite>,
    clash_forever: bool,
    mutations: usize,
}

impl Fake {
    fn seed(&self, state: RoomState) {
        self.inner
            .lock()
            .expect("lock")
            .rooms
            .insert(state.room_id.clone(), state);
    }

    fn inject(&self, external: impl FnOnce(&mut RoomState) + Send + 'static) {
        self.inner
            .lock()
            .expect("lock")
            .inject
            .push(Box::new(external));
    }

    #[allow(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "fake mirrors the async store harness; the closure shape must stay a future."
    )]
    async fn load(&self, room_id: &str) -> Result<Option<RoomState>, RoomStoreError> {
        Ok(self.inner.lock().expect("lock").rooms.get(room_id).cloned())
    }

    #[allow(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "fake mirrors the async store harness; the closure shape must stay a future."
    )]
    async fn cas(&self, expected: u64, next: RoomState) -> Result<CasOutcome, RoomStoreError> {
        let mut inner = self.inner.lock().expect("lock");
        if let Some(external) = inner.inject.pop()
            && let Some(current) = inner.rooms.get_mut(&next.room_id)
        {
            external(current);
        }
        let Some(current) = inner.rooms.get(&next.room_id).cloned() else {
            return Ok(CasOutcome::Missing);
        };
        if inner.clash_forever || current.revision != expected {
            return Ok(CasOutcome::Conflict(Some(current)));
        }
        let key = next.room_id.clone();
        inner.rooms.insert(key.clone(), next);
        let saved = inner.rooms.get(&key).cloned().expect("just stored");
        Ok(CasOutcome::Applied(saved))
    }
}

fn item(id: &str) -> PlaylistItem {
    PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: id.to_owned(),
        name: id.to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: String::new(),
        source_url: format!("https://example.com/{id}.mp4"),
        playable_url: String::new(),
        ingest_status: "resolving".to_owned(),
        ..Default::default()
    }
}

fn playlist_ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: Some("u1"),
        now_ms: 1001,
        playlist_limit: 50,
        action_log_limit: 500,
    }
}

#[tokio::test]
async fn conflicting_write_is_retried_and_second_attempt_applies() {
    let fake = Fake::default();
    fake.seed(create_room_state("r1", "u1", OwnerKind::User, 1000));
    // A concurrent winner commits between our load and our CAS.
    fake.inject(|state: &mut RoomState| {
        state.playlist.push(item("winner"));
        state.revision += 1;
    });
    let (saved, ()) = room_state_update_with(
        || fake.load("r1"),
        |expected, next| fake.cas(expected, next),
        |state: &mut RoomState| {
            let mut inner = fake.inner.lock().expect("lock");
            inner.mutations += 1;
            state.playback.paused = false;
            Ok::<(), String>(())
        },
    )
    .await
    .expect("retry must win");
    assert_eq!(fake.inner.lock().expect("lock").mutations, 2);
    assert!(!saved.playback.paused, "loser's mutation applied");
    assert_eq!(saved.playlist.len(), 1, "winner's item kept");
    assert_eq!(saved.revision, 2);
}

#[tokio::test]
async fn exhausted_retries_return_conflict_error() {
    let fake = Fake::default();
    fake.seed(create_room_state("r1", "u1", OwnerKind::User, 1000));
    fake.inner.lock().expect("lock").clash_forever = true;
    let err = room_state_update_with(
        || fake.load("r1"),
        |expected, next| fake.cas(expected, next),
        |state: &mut RoomState| {
            let mut inner = fake.inner.lock().expect("lock");
            inner.mutations += 1;
            state.playback.paused = false;
            Ok::<(), String>(())
        },
    )
    .await
    .expect_err("clashing forever must exhaust");
    assert!(
        matches!(err, RoomStateUpdateError::Conflict),
        "unexpected error: {err:?}"
    );
    assert_eq!(
        fake.inner.lock().expect("lock").mutations,
        ROOM_STATE_CAS_MAX_ATTEMPTS
    );
}

#[tokio::test]
#[allow(
    clippy::cast_possible_wrap,
    reason = "expected ranges over 1..=3; `as` cannot wrap."
)]
async fn revision_increments_on_every_successful_write() {
    let fake = Fake::default();
    fake.seed(create_room_state("r1", "u1", OwnerKind::User, 1000));
    for expected in 1..=3u64 {
        let (saved, ()) = room_state_update_with(
            || fake.load("r1"),
            |rev, next| fake.cas(rev, next),
            |state: &mut RoomState| {
                state.updated_at = from_unix_millis(1000 + expected as i64);
                Ok::<(), String>(())
            },
        )
        .await
        .expect("uncontended write");
        assert_eq!(saved.revision, expected);
    }
}

#[tokio::test]
async fn concurrent_play_and_playlist_title_both_survive() {
    use bakawatch_realtime::playlist::player_writeback::item_title;
    use bakawatch_schema::shared::playlist::command::decode_playlist_command;

    type LoadFut = Pin<Box<dyn Future<Output = Result<Option<RoomState>, RoomStoreError>> + Send>>;
    let fake = std::sync::Arc::new(Fake::default());
    let mut seeded = create_room_state("r1", "u1", OwnerKind::User, 1000);
    // The title write-back needs an item to retitle.
    seeded.playlist.push(PlaylistItem {
        id: "item-0".to_owned(),
        name: "old".to_owned(),
        ..Default::default()
    });
    fake.seed(seeded);
    let ctx = playlist_ctx();
    // Sanity: `playlist:add:url` is not a decodable socket command; the queue
    // op is unchanged.
    decode_playlist_command("playlist:add:url", &json!({"type": "playlist:add:url"}))
        .expect_err("retired socket command must not decode");
    // Winner: playlist:item:title commits first (revision 0 -> 1).
    let (after_add, ()) = room_state_update_with(
        || fake.load("r1"),
        |rev, next| fake.cas(rev, next),
        |state: &mut RoomState| {
            item_title(state, "item-0", "new", &ctx).map_err(|e| e.code().to_owned())
        },
    )
    .await
    .expect("title commits");
    assert_eq!(after_add.playlist[0].name, "new");
    assert_eq!(after_add.revision, 1);
    // Loser: playback:play read revision 0 before the add, so its first CAS
    // conflicts and the retry replays the op on the winner's record.
    let stale = create_room_state("r1", "u1", OwnerKind::User, 1000);
    let stale_first = AtomicBool::new(true);
    let (after_play, ()) = room_state_update_with(
        || -> LoadFut {
            if stale_first.swap(false, Ordering::SeqCst) {
                let stale = stale.clone();
                Box::pin(async move { Ok(Some(stale)) })
            } else {
                let owned = std::sync::Arc::clone(&fake);
                Box::pin(async move { owned.load("r1").await })
            }
        },
        |rev, next| fake.cas(rev, next),
        |state: &mut RoomState| {
            apply_play(state, None, "u1", 1002, 500);
            Ok::<(), PlaybackError>(())
        },
    )
    .await
    .expect("play retries onto the winner");
    assert!(!after_play.playback.paused, "play applied");
    assert_eq!(after_play.playlist.len(), 1, "title survived");
    assert_eq!(after_play.playlist[0].name, "new");
    assert_eq!(after_play.revision, 2);
}
