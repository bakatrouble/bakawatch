//! `POST /api/media/local`: always `410 upload-disabled`.
//!
//! Local media is never uploaded to the server. The providing browser keeps
//! the `File` and serves byte ranges on demand over WebSocket, proxied by
//! `GET /api/media/local/{id}`.

pub mod gate;
pub mod range;

use axum::{Router, http::StatusCode, response::Response, routing::post};

use crate::routes::transport::problem::problem_response;

/// Local upload (always disabled).
/// The provider browser holds the file; the server takes no upload.
/// @route POST /api/media/local
/// @tag Media
/// @scope http
/// @security none
/// @return 410: $ProblemBody application/problem+json "Uploads are disabled; the provider browser holds the file"
async fn local_upload_disabled() -> Response {
    problem_response(StatusCode::GONE, "upload-disabled", None)
}

/// Build the local-upload route.
pub fn router() -> Router {
    Router::new().route("/media/local", post(local_upload_disabled))
}
