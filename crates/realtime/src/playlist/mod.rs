//! Playlist mutations: commands, advance, import, preview, and local files.
//! The REST pipeline lives in [`rest`].

pub mod advance;
pub mod cmd;
pub mod import;
pub mod local;
pub mod player_writeback;
pub mod preview;
pub mod preview_jellyfin;
pub mod rest;

#[cfg(test)]
mod advance_gate_tests;
#[cfg(test)]
mod preview_jellyfin_tests;
