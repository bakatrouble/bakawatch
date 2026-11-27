//! Room lifecycle: admission (create and join), slug claims, deletion, and
//! the sweep of empty temporary rooms.

pub mod admission;
pub mod delete;
pub mod leftovers;
pub mod prune;
pub mod slugs;
pub mod sweep;
