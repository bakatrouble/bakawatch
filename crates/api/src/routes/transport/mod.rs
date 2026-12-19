//! Transport plumbing shared by every route: problem responses, origin guard,
//! health and the browser telemetry config.

pub mod health;
pub mod origin_guard;
pub mod problem;
pub mod telemetry;
pub mod tunnel;
