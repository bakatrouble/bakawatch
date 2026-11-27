//! Room engine: lifecycle (admission, delete, prune, sweep), the settings and
//! role/kick writes, moderation, and the CAS store. The pure room rules live in
//! `bakawatch-schema::room::rules`.

pub mod lifecycle;
pub mod moderation;
pub mod participant_kick;
pub mod participant_role;
pub mod settings;
pub mod store;
