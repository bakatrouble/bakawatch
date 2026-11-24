//! Room rules: the changes a room record may take, and the action-log
//! writers that record them. The record and its value types live in
//! `bakawatch-schema::room`.

pub mod actionlog;
pub mod display_name;
pub mod gate;
pub mod lifecycle;
pub mod moderation;
pub mod ownership;
pub mod participant_kick;
pub mod participant_role;
pub mod playback;
pub mod presence;
pub mod security;
pub mod settings;
pub mod state;
pub mod store;
