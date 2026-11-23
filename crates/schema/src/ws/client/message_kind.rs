//! Rate-limit kind of a client message: which bucket it draws from.

/// WS message kinds with a per-`(room, user)` bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MessageKind {
    /// `seek:preview`: 480 per 24 s.
    SeekPreview,
    /// `playback:seek`: 60 per 6 s (10 per second sustained).
    PlaybackSeek,
    /// `participant:update`: 30 per 15 s.
    ParticipantUpdate,
    /// `webrtc:signal`: 60 cells per 20 s, 4 cells per message.
    WebrtcSignal,
    /// `playlist:preview`: 30 per minute.
    PlaylistPreview,
}
