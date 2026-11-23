//! Room rules: the changes a room record may take, and the action-log
//! writers that record them. The record and its value types live in
//! `bakawatch-schema::room`.

pub mod actionlog;
pub mod display_name;
pub mod ownership;
pub mod security;
pub mod state;
