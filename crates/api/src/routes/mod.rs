//! HTTP endpoints (REST): route handlers. Wire DTOs live under [`schema`].

pub mod account_delete;
pub mod account_display;
pub mod account_routes;
pub mod admin;
pub mod admin_rooms;
pub mod admin_store;
pub mod auth;
pub mod health;
pub mod http_problem;
pub mod local;
pub mod local_gate;
pub mod local_hls;
pub mod local_range;
pub mod me;
pub mod media_check;
pub mod my_rooms;
pub mod oidc_link;
pub mod oidc_routes;
pub mod origin_guard;
pub mod otlp;
pub mod playlist;
pub mod playlist_access;
pub mod playlist_store;
pub mod proxy;
pub mod rooms;
pub mod thumbnails;

use crate::schema;
pub use health::HealthState;
