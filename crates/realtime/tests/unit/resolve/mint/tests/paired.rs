//! Paired-HLS master tests: children become proxy URLs, private children
//! are dropped, through the store-backed token store.

use super::*;
use bakawatch_egress::guard::AllowList;
use bakawatch_store::repos::tokens::PROXY_PATH_PREFIX;

fn public_video(id: &str, height: u32, src: &str) -> PairedVideo {
    PairedVideo {
        id: id.to_owned(),
        src: src.to_owned(),
        height,
        width: Some(height * 16 / 9),
        bandwidth: 1,
        codec: "avc1.640028".to_owned(),
    }
}

fn public_audio(src: &str) -> PairedAudio {
    PairedAudio {
        id: "a".to_owned(),
        src: src.to_owned(),
        codec: "mp4a.40.2".to_owned(),
        language: Some("en".to_owned()),
        label: "English".to_owned(),
    }
}

async fn finalized_paired_body(
    store: &Store,
    master: String,
    videos: Vec<PairedVideo>,
    audio: PairedAudio,
) -> String {
    let mut state = seeded_state("https://example.com/watch?v=1", "", "resolving");
    let mut media = relay_media("https://cdn.example/master.m3u8");
    media.paired_hls = Some(PairedHls {
        master_playlist: master,
        videos,
        audios: vec![audio],
    });
    let allow = AllowList::empty();
    finalize_resolve(
        &mut state,
        store,
        &FakeDns,
        Ok(media),
        &ctx(),
        &target(&allow),
    )
    .await
    .expect("applies");
    assert_eq!(state.playlist[0].ingest_status, "ready");
    let token = state.playlist[0]
        .playable_url
        .strip_prefix(PROXY_PATH_PREFIX)
        .expect("same-origin proxy playable")
        .to_owned();
    store
        .tokens
        .token_get(&token)
        .await
        .expect("get")
        .expect("present")
        .playlist_body
        .expect("synthetic body")
}

#[tokio::test]
async fn paired_hls_mints_only_the_master() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let mut state = seeded_state("https://example.com/watch?v=1", "", "resolving");
    let mut media = relay_media("https://cdn.example/master.m3u8");
    media.paired_hls = Some(PairedHls {
        videos: Vec::new(),
        audios: vec![public_audio("https://cdn.example/a.m3u8")],
        master_playlist: "#EXTM3U\n#PAIRED\n".to_owned(),
    });
    let allow = AllowList::empty();
    finalize_resolve(
        &mut state,
        &store,
        &FakeDns,
        Ok(media),
        &ctx(),
        &target(&allow),
    )
    .await
    .expect("applies");
    let token = state.playlist[0]
        .playable_url
        .strip_prefix(PROXY_PATH_PREFIX)
        .expect("same-origin proxy playable")
        .to_owned();
    let payload = store
        .tokens
        .token_get(&token)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(payload.playlist_body.as_deref(), Some("#EXTM3U\n#PAIRED\n"));
    assert_eq!(payload.url, "https://cdn.example/master.m3u8");
}

#[tokio::test]
async fn paired_master_children_become_proxy_urls() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let videos = vec![
        public_video("v720", 720, "https://cdn.example/v720.m3u8"),
        public_video("v360", 360, "https://cdn.example/v360.m3u8"),
    ];
    let audio = public_audio("https://cdn.example/a.m3u8");
    let master = build_paired_master(&videos, std::slice::from_ref(&audio));
    let body = finalized_paired_body(&store, master, videos, audio).await;
    assert!(
        !body.contains("https://") && !body.contains("http://"),
        "no raw child URL: {body}"
    );
    assert!(
        body.contains(PROXY_PATH_PREFIX),
        "children are proxy URLs: {body}"
    );
    assert!(body.contains("#EXT-X-STREAM-INF"), "variants kept: {body}");
}

#[tokio::test]
async fn paired_master_private_child_is_dropped_not_leaked() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let videos = vec![public_video("v720", 720, "https://cdn.example/v720.m3u8")];
    let audio = public_audio("https://cdn.example/a.m3u8");
    let mut master = build_paired_master(&videos, std::slice::from_ref(&audio));
    master.push_str(
        "#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=1920x1080\nhttp://192.168.1.20/v1080.m3u8\n",
    );
    let body = finalized_paired_body(&store, master, videos, audio).await;
    assert!(!body.contains("192.168"), "private URL dropped: {body}");
    assert!(
        !body.contains("https://") && !body.contains("http://"),
        "no raw child URL: {body}"
    );
    assert!(
        body.contains("PROXY-BLOCKED"),
        "blocked child leaves a comment: {body}"
    );
    assert!(
        body.contains(PROXY_PATH_PREFIX),
        "public children still proxied: {body}"
    );
}
