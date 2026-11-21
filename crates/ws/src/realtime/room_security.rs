//! Room join passwords and the default join role (SYNC-202 step 1).
//!
//! Moved to [`bakasync_domain::room_security`]; this module re-exports every
//! item so existing `crate::realtime::room_security::*` paths keep working
//! unchanged.

pub use bakasync_domain::room_security::{
    ParticipantRoleError, RoomSecurityError, RoomSecurityPublic, bump_admission,
    clear_join_password, public_projection, set_default_role, set_join_password,
    set_participant_role, set_youtube_iframe, verify_join_password,
};
