//! Playlist command tests (T12): fake resolver, fake DNS, no network.
//!
//! Pure-op coverage for `playlist:*`: limit and SSRF rejection on add,
//! bounds checks, index tracking across reorder/remove, retry running the
//! resolver, per-mutation action-log entries, and write-back guards.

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

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::{DnsLookup, DnsLookupError};
use bakawatch_media::resolve::cors_probe::{CorsProbe, ProbeMethod, ProbeResponse, ProbeTransport};
use bakawatch_media::resolve::{
    ExtractFailure, Extractor, ResolveInput, ResolvedMedia, SourceKind, resolve_media_source,
};
use bakawatch_media::ytdlp::{FormatInfo, VideoInfo};
use bakawatch_realtime::playlist::advance::{AdvanceOutcome, advance};
use bakawatch_realtime::playlist::cmd::{
    PlaylistCmdError, PlaylistCtx, add_resolving, apply_resolve_error, apply_resolved, remove,
    reorder, retry_reset,
};
use bakawatch_realtime::playlist::player_writeback::{item_duration, item_error, item_title};
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, PendingSkip, RoomState, SponsorPlayback};
use bakawatch_schema::shared::AdvanceReason;
use bakawatch_schema::shared::PlaybackMode;

struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        if hostname == "private.test" {
            return Ok(vec!["10.0.0.1".parse().unwrap()]);
        }
        Ok(vec!["93.184.216.34".parse().unwrap()])
    }
}

struct FakeExtractor {
    called: Arc<AtomicBool>,
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "fake of an async trait for hermetic tests; nothing to await."
)]
impl Extractor for FakeExtractor {
    async fn extract(
        &self,
        _url: &str,
        _format_args: &[String],
    ) -> Result<VideoInfo, ExtractFailure> {
        self.called.store(true, Ordering::SeqCst);
        Ok(VideoInfo {
            chapters: Vec::new(),
            title: "Fake Video".to_owned(),
            duration_secs: Some(120),
            author: None,
            is_live: false,
            formats: vec![FormatInfo {
                format_id: "f720".to_owned(),
                url: Some("https://cdn.example/720.mp4".to_owned()),
                ext: "mp4".to_owned(),
                height: Some(720),
                width: None,
                video_codec: Some("avc1".to_owned()),
                audio_codec: Some("mp4a".to_owned()),
                filesize: None,
                language: None,
                format_note: None,
                audio_is_default: false,
            }],
            subtitles: Vec::new(),
            language: None,
            extractor: "fake".to_owned(),
        })
    }
}

struct FakeProbe;

#[allow(
    clippy::unused_async_trait_impl,
    reason = "fake of an async trait for hermetic tests; nothing to await."
)]
impl ProbeTransport for FakeProbe {
    async fn fetch(&self, _method: ProbeMethod, _url: &str) -> Option<ProbeResponse> {
        Some(ProbeResponse {
            status: 200,
            allow_origin: Some("*".to_owned()),
            content_type: Some("video/webm".to_owned()),
        })
    }
}

fn ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: Some("u1"),
        now_ms: 1000,
        playlist_limit: 50,
        action_log_limit: 500,
    }
}

fn state() -> RoomState {
    create_room_state("room-1", "u1", OwnerKind::User, 1)
}

/// Insert an item and mark it ready with canned metadata (no resolver run).
fn add_ready(state: &mut RoomState, ctx: &PlaylistCtx<'_>, url: &str) -> String {
    let dns = FakeDns;
    let allow = AllowList::empty();
    let id = add_resolving(state, url, None, ctx, &dns, &allow).expect("add");
    let media = ResolvedMedia {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        source_url: url.to_owned(),
        playable_url: "https://cdn.example/720.mp4".to_owned(),
        title: format!("title for {url}"),
        duration_secs: Some(120),
        author: None,
        playback_mode: PlaybackMode::Direct,
        source_kind: SourceKind::Extracted,
        streams: vec![],
        default_stream_id: None,
        text_tracks: vec![],
        audio_tracks: vec![],
        is_live: false,
        paired_hls: None,
        thumbnail_url: None,
        unavailable_text_tracks: Vec::new(),
    };
    apply_resolved(state, &id, &media, ctx).expect("resolve");
    id
}

#[test]
fn add_at_limit_rejected_with_playlist_limit() {
    let mut s = state();
    let limited = PlaylistCtx {
        playlist_limit: 1,
        ..ctx()
    };
    add_ready(&mut s, &limited, "https://cdn.example/a.mp4");
    let dns = FakeDns;
    let err = add_resolving(
        &mut s,
        "https://cdn.example/b.mp4",
        None,
        &limited,
        &dns,
        &AllowList::empty(),
    )
    .expect_err("full room rejects adds");
    assert_eq!(err, PlaylistCmdError::Limit);
    assert_eq!(err.code(), "playlist_limit");
    assert_eq!(s.playlist.len(), 1);
}

#[test]
fn add_private_host_rejected_without_resolve() {
    let mut s = state();
    let dns = FakeDns;
    let err = add_resolving(
        &mut s,
        "http://127.0.0.1:8096/videos/x",
        None,
        &ctx(),
        &dns,
        &AllowList::empty(),
    )
    .expect_err("loopback is blocked");
    assert!(matches!(err, PlaylistCmdError::Ssrf(_)));
    assert_eq!(err.code(), "ssrf_blocked");
    assert!(s.playlist.is_empty(), "rejected add inserts nothing");
    assert!(s.action_log.is_empty(), "rejected add logs nothing");
}

/// Assert that advancing past `id` is a no-op for `reason`.
fn assert_advance_noop(
    s: &mut RoomState,
    id: &str,
    reason: AdvanceReason,
    can_mutate: bool,
    c: &PlaylistCtx<'_>,
) {
    let outcome = advance(s, id, reason, c, can_mutate);
    assert!(matches!(outcome, Ok(AdvanceOutcome::Noop)), "noop advance");
}

fn skip_hands_playback_to_next(s: &mut RoomState, head: &str, next: &str, c: &PlaylistCtx<'_>) {
    s.playback.paused = true;
    let outcome = advance(s, head, AdvanceReason::Skip, c, true).expect("skip applies");
    assert!(matches!(outcome, AdvanceOutcome::Advanced { index: 0 }));
    assert_eq!(s.playlist.len(), 1);
    assert_eq!(s.playlist[0].id, next);
    assert!(!s.playback.paused);
    assert_eq!(s.playback.timeline_anchor_ms, 0);
}

#[test]
fn advance_stale_or_last_item_is_noop() {
    let mut s = state();
    let c = ctx();
    let a = add_ready(&mut s, &c, "https://cdn.example/a.mp4");
    let b = add_ready(&mut s, &c, "https://cdn.example/b.mp4");
    let rev = s.structural_revision;
    let log_len = s.action_log.len();
    // The head item is current: advancing past the other id is stale.
    assert_advance_noop(&mut s, &b, AdvanceReason::Ended, false, &c);
    assert_eq!(s.playlist.len(), 2, "stale advance removes nothing");
    assert_eq!(s.structural_revision, rev, "stale advance bumps nothing");
    assert_eq!(s.action_log.len(), log_len, "stale advance logs nothing");
    // Skip past the head: the next item plays from 0, unpaused.
    skip_hands_playback_to_next(&mut s, &a, &b, &c);
    // The last item is never removed by advance.
    let rev = s.structural_revision;
    assert_advance_noop(&mut s, &b, AdvanceReason::Skip, true, &c);
    assert_eq!(s.playlist.len(), 1);
    assert_eq!(s.structural_revision, rev);
}

#[test]
fn reorder_moving_the_head_restarts_the_timeline() {
    let mut s = state();
    let c = ctx();
    let a = add_ready(&mut s, &c, "https://cdn.example/a.mp4");
    let b = add_ready(&mut s, &c, "https://cdn.example/b.mp4");
    add_ready(&mut s, &c, "https://cdn.example/c.mp4");
    s.playback.timeline_anchor_ms = 4_000;
    // Moving another item in front of the head hands it the current slot.
    reorder(&mut s, 1, 0, &c).expect("reorder");
    assert_eq!(s.playlist[0].id, b, "b moved to the front");
    assert_eq!(
        s.playlist.first().map(|i| i.id.clone()),
        Some(b.clone()),
        "the head is the current item"
    );
    assert_eq!(s.playback.timeline_anchor_ms, 0, "the timeline restarts");
    // Reordering the head itself keeps the current item and its timeline.
    s.playback.timeline_anchor_ms = 2_500;
    reorder(&mut s, 0, 1, &c).expect("reorder head");
    assert_eq!(s.playlist[1].id, b, "the head moved back");
    assert_eq!(s.playlist[0].id, a, "the next item is current now");
    assert_eq!(s.playback.timeline_anchor_ms, 0, "the timeline restarts");
    assert_eq!(reorder(&mut s, 5, 0, &c), Err(PlaylistCmdError::OutOfRange));
}

#[test]
fn remove_current_item_hands_playback_to_the_next() {
    let mut s = state();
    let c = ctx();
    let a = add_ready(&mut s, &c, "https://cdn.example/a.mp4");
    let b = add_ready(&mut s, &c, "https://cdn.example/b.mp4");
    let cc = add_ready(&mut s, &c, "https://cdn.example/c.mp4");
    s.playback.timeline_anchor_ms = 3_000;
    // Removing a later item leaves the current item and its timeline alone.
    remove(&mut s, &b, &c).expect("remove queued");
    assert_eq!(s.playlist.first().map(|i| i.id.clone()), Some(a.clone()));
    assert_eq!(s.playback.timeline_anchor_ms, 3_000, "timeline untouched");
    // Removing the head hands playback to the next item from 0.
    remove(&mut s, &a, &c).expect("remove current");
    assert_eq!(s.playlist.first().map(|i| i.id.clone()), Some(cc.clone()));
    assert_eq!(s.playback.timeline_anchor_ms, 0, "timeline restarts");
    remove(&mut s, &cc, &c).expect("remove last");
    assert_eq!(s.playlist, [] as [bakawatch_schema::room::PlaylistItem; 0]);
}

#[tokio::test]
async fn retry_resets_and_resolver_marks_ready() {
    let mut s = state();
    let c = ctx();
    let url = "https://example.com/watch?v=abc123";
    let id = add_ready(&mut s, &c, url);
    apply_resolve_error(&mut s, &id, "boom", &c).expect("error");
    assert_eq!(s.playlist[0].ingest_status, "error");
    retry_reset(&mut s, &id, &c).expect("retry");
    assert_eq!(s.playlist[0].ingest_status, "resolving");
    assert!(
        s.playlist[0].ingest_error.is_none(),
        "retry clears the error"
    );
    // Run the fake resolver (no network) and apply the result.
    let called = Arc::new(AtomicBool::new(false));
    let extractor = FakeExtractor {
        called: called.clone(),
    };
    let allow = AllowList::empty();
    let dns = FakeDns;
    let cors = CorsProbe::new(FakeProbe);
    let media = resolve_media_source(ResolveInput {
        url,
        name: None,
        allow: &allow,
        dns: &dns,
        extractor: &extractor,
        cors: &cors,
        jellyfin: &[],
    })
    .await
    .expect("fake resolver succeeds");
    apply_resolved(&mut s, &id, &media, &c).expect("ready");
    assert!(called.load(Ordering::SeqCst), "retry ran the resolver");
    assert_eq!(s.playlist[0].ingest_status, "ready");
    assert_eq!(s.playlist[0].playable_url, media.playable_url);
}

#[test]
fn every_mutation_appends_action_log() {
    let mut s = state();
    let c = ctx();
    let rev0 = s.structural_revision;
    let a = add_ready(&mut s, &c, "https://cdn.example/a.mp4");
    let id = add_ready(&mut s, &c, "https://cdn.example/b.mp4");
    advance(&mut s, &a, AdvanceReason::Skip, &c, true).expect("advance");
    item_title(&mut s, &id, "Player Title", &c).expect("title");
    item_duration(&mut s, &id, 42.0, &c).expect("duration");
    item_error(&mut s, &id, "stalled", &c).expect("error");
    remove(&mut s, &id, &c).expect("remove");
    let actions: Vec<&str> = s.action_log.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "playlist.add",
            "playlist.resolve",
            "playlist.add",
            "playlist.resolve",
            "playlist.advance",
            "playlist.item_title",
            "playlist.item_duration",
            "playlist.item_error",
            "playlist.remove",
        ]
    );
    // Resolver write-backs (resolve, item error) log but leave the playlist
    // structure alone: only the other mutations bump the structural revision.
    let structural = actions
        .iter()
        .filter(|action| !matches!(**action, "playlist.resolve" | "playlist.item_error"))
        .count();
    assert_eq!(
        s.structural_revision,
        rev0 + structural as u64,
        "each structural mutation bumps the revision once"
    );
}

#[test]
fn write_backs_reject_unknown_item() {
    let mut s = state();
    let c = ctx();
    let id = add_ready(&mut s, &c, "https://cdn.example/a.mp4");
    for result in [
        item_title(&mut s, "nope", "T", &c),
        item_duration(&mut s, "nope", 1.0, &c),
        item_error(&mut s, "nope", "x", &c),
    ] {
        assert_eq!(result, Err(PlaylistCmdError::NotFound));
    }
    assert_eq!(PlaylistCmdError::NotFound.code(), "item_not_found");
    assert_eq!(
        item_duration(&mut s, &id, -1.0, &c),
        Err(PlaylistCmdError::BadPayload),
        "negative durations are rejected"
    );
}

#[test]
fn advancing_drops_the_sponsorblock_state_of_the_old_item() {
    let mut s = state();
    let c = ctx();
    let first = add_ready(&mut s, &c, "https://cdn.example/a.mp4");
    add_ready(&mut s, &c, "https://cdn.example/b.mp4");
    s.playback.sponsor = Some(Box::new(SponsorPlayback {
        item_id: first.clone(),
        pending: Some(PendingSkip {
            start_ms: 10_000,
            end_ms: 20_000,
            category: "sponsor".to_owned(),
            since_ms: c.now_ms,
        }),
        cancelled: Vec::new(),
        last_skip: None,
    }));
    let outcome = advance(&mut s, &first, AdvanceReason::Skip, &c, true).expect("advance");
    assert_eq!(outcome, AdvanceOutcome::Advanced { index: 0 });
    assert!(
        s.playback.sponsor.is_none(),
        "the new head item starts without the old item's skip state"
    );
}
