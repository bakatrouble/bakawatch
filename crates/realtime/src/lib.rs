//! Room engine: admission, slugs, identity, persisted room state, dispatch
//! (router and join flows), presence, playback and playlist mutations,
//! deletion, sweep, and the background jobs (duration, thumbnail, live
//! resolve, stale refresh, reclaim).
//!
//! The engine depends on [`bakasync_domain`], [`bakasync_store`], and
//! [`bakasync_media`] only. The socket transport (`bakasync-ws`) depends on
//! this crate, never the reverse.
//!
//! * [`config`]: the engine-owned [`config::WsConfig`] filled from the API
//!   serve config (the crate never imports the config layer).

// See the crate `Cargo.toml [lints]`: test code may unwrap/expect freely,
// while production builds warn on panicking helpers.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::dbg_macro,
        clippy::todo,
        clippy::unimplemented
    )
)]

pub mod admission;
pub mod argon;
pub mod config;
pub mod delete;
pub mod delete_store;
pub mod dispatch;
pub mod gate;
pub mod identity;
pub mod playback;
pub mod playlist_advance;
pub mod playlist_cmd;
pub mod playlist_duration;
pub mod playlist_first_play;
pub mod playlist_import;
pub mod playlist_live;
pub mod playlist_local;
pub mod playlist_mint;
pub mod playlist_stale_refresh;

pub mod playlist_preview;
pub mod playlist_reclaim;
pub mod playlist_thumbnail;
pub mod presence;
pub mod slugs;
pub mod store;
pub mod sweep;

#[cfg(test)]
mod advance_gate_tests;
#[cfg(test)]
mod seek_log_tests;
#[cfg(test)]
mod timeline_tests;

/// Spawned-kevy server for the realtime tests: tests connect the
/// store's Valkey-backed [`Store`](bakasync_store::valkey::Store) through
/// [`bakasync_store::test_helpers`], never an in-memory map.
#[cfg(test)]
#[path = "../../../tests/support/kevy_server.rs"]
mod kevy_server;

/// Connect the store's Valkey-backed token store to a fresh spawned kevy
/// server, or `None` (the test skips) when kevy is unavailable.
#[cfg(test)]
pub(crate) async fn token_store() -> Option<(kevy_server::KevyServer, bakasync_store::valkey::Store)>
{
    let server = kevy_server::KevyServer::try_start()?;
    let store = bakasync_store::test_helpers::connect_store(&server.url())
        .await
        .expect("connect to kevy");
    Some((server, store))
}

pub use playback::{
    apply_command, apply_loop_playlist, apply_loop_video, apply_pause, apply_play, apply_rate,
    apply_seek, control_event as playback_control_event,
};
pub use presence::{
    MAX_VIEWER_PREFERENCES, PresenceError, apply_participant_update, apply_seek_preview,
    apply_viewer_preferences, presence_entry,
};
pub use store::{
    ROOM_STATE_CAS_MAX_ATTEMPTS, RoomStateUpdateError, SaveRoomState, StoreOwnerKindResolver,
    room_state_update, room_state_update_with,
};
