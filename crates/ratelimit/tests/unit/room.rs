use std::time::Duration;

use bakawatch_schema::ws::MessageKind;

use bakawatch_ratelimit::room::*;
use governor::clock::FakeRelativeClock;

fn key(room: &str, user: &str) -> RoomUser {
    RoomUser::new(room, user)
}

/// Buckets on a fake clock that only moves when a test advances it, so a
/// burst never refills while the test runs (the wall clock would, on a slow
/// machine).
fn frozen_limits() -> RoomLimits<FakeRelativeClock> {
    RoomLimits::with_clock(&FakeRelativeClock::default())
}

#[test]
fn cursor_point_allows_burst_then_denies() {
    let limits = frozen_limits();
    let k = key("room-a", "guest-1");
    for _ in 0..CURSOR_POINT_CELLS {
        assert!(limits.check(MessageKind::CursorPoint, &k).allowed);
    }
    let denied = limits.check(MessageKind::CursorPoint, &k);
    assert!(!denied.allowed);
    assert!(denied.retry_after <= CURSOR_POINT_PERIOD);
}

#[test]
fn seek_preview_allows_burst_then_denies() {
    let limits = frozen_limits();
    let k = key("room-a", "user-1");
    for _ in 0..SEEK_PREVIEW_CELLS {
        assert!(limits.check(MessageKind::SeekPreview, &k).allowed);
    }
    let denied = limits.check(MessageKind::SeekPreview, &k);
    assert!(!denied.allowed);
    assert!(denied.retry_after > Duration::ZERO);
}

#[test]
fn buckets_are_per_room_and_user() {
    let limits = frozen_limits();
    let a = key("room-a", "user-1");
    for _ in 0..SEEK_PREVIEW_CELLS {
        assert!(limits.check(MessageKind::SeekPreview, &a).allowed);
    }
    assert!(!limits.check(MessageKind::SeekPreview, &a).allowed);
    // Same user, other room: fresh bucket.
    assert!(
        limits
            .check(MessageKind::SeekPreview, &key("room-b", "user-1"))
            .allowed
    );
    // Same room, other user: fresh bucket.
    assert!(
        limits
            .check(MessageKind::SeekPreview, &key("room-a", "user-2"))
            .allowed
    );
}

#[test]
fn each_kind_enforces_its_own_burst() {
    let limits = frozen_limits();
    let k = key("room-a", "user-1");
    for _ in 0..PLAYBACK_SEEK_CELLS {
        assert!(limits.check(MessageKind::PlaybackSeek, &k).allowed);
    }
    assert!(!limits.check(MessageKind::PlaybackSeek, &k).allowed);
    for _ in 0..PARTICIPANT_UPDATE_CELLS {
        assert!(limits.check(MessageKind::ParticipantUpdate, &k).allowed);
    }
    assert!(!limits.check(MessageKind::ParticipantUpdate, &k).allowed);
}

#[test]
fn playback_toggle_allows_burst_then_denies() {
    let limits = frozen_limits();
    let k = key("room-a", "user-1");
    for _ in 0..PLAYBACK_TOGGLE_CELLS {
        assert!(limits.check(MessageKind::PlaybackToggle, &k).allowed);
    }
    let denied = limits.check(MessageKind::PlaybackToggle, &k);
    assert!(!denied.allowed);
    assert!(denied.retry_after <= PLAYBACK_TOGGLE_PERIOD);
}

#[test]
fn playlist_preview_allows_thirty_per_minute() {
    use bakawatch_ratelimit::room::PLAYLIST_PREVIEW_CELLS;
    use bakawatch_schema::ws::MessageKind;
    let limits = frozen_limits();
    let k = key("room-a", "user-1");
    for _ in 0..PLAYLIST_PREVIEW_CELLS {
        assert!(limits.check(MessageKind::PlaylistPreview, &k).allowed);
    }
    let denied = limits.check(MessageKind::PlaylistPreview, &k);
    assert!(!denied.allowed);
    assert!(denied.retry_after > Duration::ZERO);
}

#[test]
fn webrtc_signal_consumes_a_batch_of_four() {
    let limits = frozen_limits();
    let k = key("room-a", "user-1");
    // 60 cells / 4 per message = 15 messages fit.
    for _ in 0..(WEBRTC_SIGNAL_CELLS / WEBRTC_SIGNAL_BATCH) {
        assert!(limits.check(MessageKind::WebrtcSignal, &k).allowed);
    }
    assert!(!limits.check(MessageKind::WebrtcSignal, &k).allowed);
}

#[test]
fn room_join_allows_burst_per_room_and_user_then_denies() {
    use bakawatch_ratelimit::room::ROOM_JOIN_CELLS;
    let limits = frozen_limits();
    let k = key("room-a", "guest-1");
    for _ in 0..ROOM_JOIN_CELLS {
        assert!(limits.check(MessageKind::RoomJoin, &k).allowed);
    }
    let denied = limits.check(MessageKind::RoomJoin, &k);
    assert!(!denied.allowed);
    assert!(denied.retry_after > Duration::ZERO);
    // Another user in the same room, and the same user in another room,
    // each have their own bucket.
    assert!(
        limits
            .check(MessageKind::RoomJoin, &key("room-a", "guest-2"))
            .allowed
    );
    assert!(
        limits
            .check(MessageKind::RoomJoin, &key("room-b", "guest-1"))
            .allowed
    );
}
