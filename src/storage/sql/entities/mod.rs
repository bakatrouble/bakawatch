//! SeaORM entities for the SQLite metadata backend (SYNC-163).
//!
//! Four small tables; SQLite types only where portable (no JSON column
//! types — room records ride as TEXT so Postgres in SYNC-165 sees the
//! same shape). Booleans are native `BOOLEAN` (integer-affinity on
//! SQLite, real boolean on Postgres); timestamps reuse the Valkey
//! encodings (`created_at` seconds-as-TEXT for accounts, millis-as-INT
//! for rooms).

pub mod account;
pub mod audit;
pub mod identity;
pub mod room;
