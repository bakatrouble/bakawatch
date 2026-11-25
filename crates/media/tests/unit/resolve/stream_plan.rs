use bakawatch_media::resolve::stream_plan::*;

use bakawatch_schema::shared::PlaybackMode;

#[test]
fn native_provider_is_direct_without_probe() {
    assert_eq!(
        plan(
            "https://www.youtube.com/watch?v=x",
            "https://www.youtube.com/watch?v=x",
            true,
            false
        ),
        PlaybackMode::Direct
    );
}

#[test]
fn cors_allowed_means_direct() {
    assert_eq!(
        plan(
            "https://cdn.example/v.mp4",
            "https://example.com/v",
            false,
            true
        ),
        PlaybackMode::Direct
    );
}

#[test]
fn cors_blocked_means_relay() {
    assert_eq!(
        plan(
            "https://cdn.example/v.mp4",
            "https://example.com/v",
            false,
            false
        ),
        PlaybackMode::Relay
    );
}

#[test]
fn private_host_relays_even_when_cors_allowed() {
    assert_eq!(
        plan(
            "http://192.168.1.20/v.m3u8",
            "http://192.168.1.20/v.m3u8",
            false,
            true
        ),
        PlaybackMode::Relay
    );
    assert_eq!(
        plan(
            "http://127.0.0.1/v.mp4",
            "http://127.0.0.1/v.mp4",
            false,
            true
        ),
        PlaybackMode::Relay
    );
}

#[test]
fn soundcloud_relays_on_either_url() {
    assert_eq!(
        plan(
            "https://cf-media.sndcdn.com/x.mp3",
            "https://soundcloud.com/artist/track",
            false,
            true
        ),
        PlaybackMode::Relay
    );
    assert_eq!(
        plan(
            "https://cdn.example/v.mp3",
            "https://soundcloud.com/artist/track",
            false,
            true
        ),
        PlaybackMode::Relay
    );
}
