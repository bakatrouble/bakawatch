//! Room rules: the changes a room record may take, and the action-log
//! writers that record them. Pure functions over `RoomState`; the engine that
//! loads, persists and fans out their results stays in `bakawatch-realtime`.

pub mod actionlog;
pub mod display_name;
pub mod gate;
pub mod ownership;
pub mod playback;
pub mod presence;
pub mod security;
pub mod state;
