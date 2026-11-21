//! SeaORM entities for the SQL metadata backend (SYNC-163 SQLite,
//! SYNC-165 Postgres).
//!
//! Four small tables; only portable column types (no JSON column types —
//! room records ride as TEXT on both backends). Booleans are native
//! `BOOLEAN` (integer-affinity on SQLite, real boolean on Postgres);
//! timestamps reuse the Valkey encodings (`created_at` seconds-as-TEXT
//! for accounts, millis-as-INT for rooms).

pub mod account;
pub mod audit;
pub mod identity;
pub mod room;
