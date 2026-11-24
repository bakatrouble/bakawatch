//! Room engine: admission, slugs, identity, persisted room state, dispatch
//! (router and join flows), presence, playback and playlist mutations,
//! deletion, sweep, and the background jobs (duration, thumbnail, live
//! resolve, stale refresh, reclaim).
//!
//! The engine depends on [`bakawatch_schema`], [`bakawatch_store`], and
//! [`bakawatch_media`] only. The socket transport (`bakawatch-ws`) depends on
//! this crate, never the reverse.
//!
//! Layout:
//!
//! * [`config`]: the [`config::RealtimeArgs`] clap group and the
//!   engine-owned [`config::WsConfig`] filled from the owning args (the crate
//!   never reads the environment).
//! * [`room`]: room rules, the persisted record, and the state mutations
//!   (playback, presence, roles, settings); [`room::lifecycle`] creates,
//!   deletes, and sweeps rooms.
//! * [`playlist`]: playlist commands, advance, import, preview, and local
//!   files; [`resolve`] runs the background resolve jobs for queued items.
//! * [`hub`]: the socket hub and fan-out; [`dispatch`]: `room:join` and the
//!   WS dispatch router.
//! * [`identity`]: anonymous identity and password hashing; [`listing`]: the
//!   admin and account room listings.

pub mod config;
pub mod dispatch;
pub mod hub;
pub mod identity;
pub mod listing;
pub mod playlist;
pub mod resolve;
pub mod room;
