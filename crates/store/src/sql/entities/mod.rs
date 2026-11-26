//! SeaORM entities for the SQL metadata backend (SQLite, Postgres).
//!
//! Column types stay portable: text, boolean, big integers, doubles for the
//! item durations, and native JSON for `rooms.sponsor_block` (`jsonb` on
//! Postgres, a `jsonb_text`-declared text-affinity column on SQLite).
//! Timestamps are unix millis, except account and identity `created_at`,
//! which keep the seconds-as-TEXT encoding. Fixed-set text columns are the
//! enums in [`enums`]; timestamps are the wrappers in [`timestamps`].

pub mod account;
pub mod audit;
pub mod enums;
pub mod identity;
pub mod playlist_chapter;
pub mod playlist_item;
pub mod playlist_segment;
pub mod room;
pub mod room_role;
pub mod sponsor_block;
pub mod timestamps;
