//! HTTP route handlers.

pub mod admin;
pub mod admin_rooms;
pub mod admin_store;
pub mod health;
pub mod local;
pub mod local_hls;
pub mod local_range;
pub mod me;
pub mod media_check;
pub mod my_rooms;
pub mod origin_guard;
pub mod otlp;
pub mod proxy;
pub mod rooms;
pub mod thumbnails;

pub use health::HealthState;
