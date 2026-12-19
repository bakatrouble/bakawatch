//! Browser telemetry config: `GET /api/telemetry`.
//!
//! The page asks before it starts its Sentry client. The DSN is public by
//! design; the answer carries no secret. With no browser DSN configured the
//! answer is `200` with `dsn: null`, and the page starts nothing.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use bakawatch_schema::http::TelemetryResponse;
use bakawatch_telemetry::config::TelemetryArgs;
use bakawatch_telemetry::init::release;

use super::tunnel::TUNNEL_PATH;

/// Browser telemetry config.
/// @route GET /api/telemetry
/// @tag Health
/// @scope http
/// @security none
/// @return 200: $TelemetryResponse "Where and how the browser reports to Sentry; `dsn` is null when off"
pub async fn telemetry(State(args): State<TelemetryArgs>) -> Json<TelemetryResponse> {
    Json(TelemetryResponse {
        dsn: args.browser_dsn(),
        tunnel: args.browser_tunnel().map(|_| TUNNEL_PATH.to_owned()),
        environment: args.environment_name(),
        release: release(),
        traces_sample_rate: args.traces_sample_rate.clamp(0.0, 1.0),
        replays_session_sample_rate: args.replays_session_sample_rate.clamp(0.0, 1.0),
        replays_on_error_sample_rate: args.replays_on_error_sample_rate.clamp(0.0, 1.0),
    })
}

/// Router serving `GET /api/telemetry`. Merge with the other routers.
pub fn router(args: TelemetryArgs) -> Router {
    Router::new()
        .route("/telemetry", get(telemetry))
        .with_state(args)
}
