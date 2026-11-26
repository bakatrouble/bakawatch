//! SeaORM entities for the SQL metadata backend (SQLite, Postgres).
//!
//! Only portable column types: text, boolean, big integers, and doubles for
//! the item durations (no JSON column types; the SponsorBlock settings ride
//! as TEXT on both backends). Timestamps are unix millis, except account
//! `created_at`, which keeps the seconds-as-TEXT encoding.

pub mod account;
pub mod audit;
pub mod identity;
pub mod playlist_chapter;
pub mod playlist_item;
pub mod playlist_segment;
pub mod room;
pub mod room_role;
