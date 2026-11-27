//! SeaORM entities for the SQL metadata backend (SQLite, Postgres).
//!
//! Column types stay portable: text, boolean, big integers, doubles for the
//! item durations, and native JSON for `rooms.sponsor_block` (`jsonb` on
//! Postgres, a `jsonb_text`-declared text-affinity column on SQLite).
//! Timestamps are `timestamp with time zone` columns, typed as sea-orm's
//! `TimeDateTimeWithTimeZone`, which is the `time::OffsetDateTime` the domain
//! holds, so no conversion sits between the row and the record. Fixed-set
//! text columns carry the domain enums of `bakawatch-schema`.

pub mod account;
pub mod audit;
pub mod identity;
pub mod playlist_chapter;
pub mod playlist_item;
pub mod playlist_segment;
pub mod room;
pub mod room_role;
pub mod sponsor_block;
