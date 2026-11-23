//! Wire DTOs for the HTTP endpoints (`bakasync_api::routes`): request and response
//! bodies plus query structs. The oas-forge `@openapi` markers travel with
//! the structs, so the generated document is unchanged by the move.

pub mod account_delete;
pub mod account_display;
pub mod account_routes;
pub mod admin;
pub mod admin_rooms;
pub mod auth;
pub mod health;
pub mod local_hls;
pub mod local_range;
pub mod me;
pub mod media_check;
pub mod my_rooms;
pub mod oidc_link;
pub mod oidc_routes;
pub mod playlist;
pub mod problem;
pub mod rate_limit;
pub mod room_settings;
pub mod rooms;
pub mod shared;
