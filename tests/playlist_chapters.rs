//! Chapters on a resolved playlist item (SYNC-260): the resolver's chapter
//! list is stamped on the item and cleared when a re-resolve has none.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]

use bakawatch_egress::guard::AllowList;
use bakawatch_media::resolve::ResolvedMedia;
use bakawatch_realtime::playlist::cmd::{PlaylistCtx, add_resolving, apply_resolved};
use bakawatch_schema::room::SourceKind;
use bakawatch_schema::room::{OwnerKind, PlaylistChapter, RoomState, create_room_state};
use bakawatch_schema::shared::PlaybackMode;

struct FakeDns;

impl bakawatch_egress::guard::DnsLookup for FakeDns {
    fn lookup(
        &self,
        _hostname: &str,
    ) -> Result<Vec<std::net::IpAddr>, bakawatch_egress::guard::DnsLookupError> {
        Ok(vec!["93.184.216.34".parse().unwrap()])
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

fn media_with_chapters(url: &str, chapters: Vec<PlaylistChapter>) -> ResolvedMedia {
    ResolvedMedia {
        sponsor_segments: Vec::new(),
        chapters,
        source_url: url.to_owned(),
        playable_url: "https://cdn.example/720.mp4".to_owned(),
        title: "Chaptered".to_owned(),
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
    }
}

#[test]
fn resolved_chapters_are_stamped_and_cleared_on_reresolve() {
    let mut s = state();
    let ctx = ctx();
    let url = "https://example.com/watch?v=chap0000001";
    let dns = FakeDns;
    let allow = AllowList::empty();
    let id = add_resolving(&mut s, url, None, &ctx, &dns, &allow).expect("add");
    let chapters = vec![
        PlaylistChapter {
            start_ms: 0,
            end_ms: 60_000,
            title: "Intro".to_owned(),
        },
        PlaylistChapter {
            start_ms: 60_000,
            end_ms: 120_000,
            title: String::new(),
        },
    ];
    apply_resolved(
        &mut s,
        &id,
        &media_with_chapters(url, chapters.clone()),
        &ctx,
    )
    .expect("resolve");
    let item = s.playlist.iter().find(|i| i.id == id).expect("item");
    assert_eq!(item.chapters, chapters);
    let wire = serde_json::to_value(item).expect("serializes");
    assert_eq!(wire["chapters"][0]["startMs"], 0);
    assert_eq!(wire["chapters"][1]["endMs"], 120_000);
    assert!(wire["chapters"][1].get("title").is_some());

    apply_resolved(&mut s, &id, &media_with_chapters(url, Vec::new()), &ctx).expect("re-resolve");
    let item = s.playlist.iter().find(|i| i.id == id).expect("item");
    assert!(item.chapters.is_empty());
    let wire = serde_json::to_value(item).expect("serializes");
    assert!(wire.get("chapters").is_none(), "empty chapters are omitted");
}
