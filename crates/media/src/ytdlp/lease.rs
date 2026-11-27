//! Resolve-lease key helpers for one playlist item.
//!
//! The live resolve path takes `media:ytdlp:resolve-lease:{room}:{item}`
//! through [`LeasesRepo`](bakawatch_store::repos::LeasesRepo) and registers
//! `room\titem` in the `media:ytdlp:pending-resolves` SET so the
//! [`reclaim`](super::reclaim) pass can find leases abandoned by a crash.
//! This module re-exports the pure member helpers and the two SET scripts.

pub use bakawatch_store::leases::{TRACK_SCRIPT, UNTRACK_SCRIPT};
pub use bakawatch_store::leases::{encode_pending_member, parse_pending_member};
