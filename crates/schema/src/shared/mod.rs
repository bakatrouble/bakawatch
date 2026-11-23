//! Shared payloads: value types the WebSocket and HTTP layers both use, plus
//! the in-process fan-out channel. Each module stays a single vocabulary.

pub mod abr;
pub mod fanout;
pub mod import_views;
pub mod join_msg;
pub mod notices;
pub mod playback_mode;
pub mod playback_msg;
pub mod playlist_msg;
pub mod presence_msg;
pub mod snapshot;
