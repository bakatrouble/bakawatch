//! `POST /api/media/local`: always `410 upload-disabled` (T22, PLAN §2.2).
//!
//! Local media is never uploaded to the server. The providing browser keeps
//! the `File` and serves byte ranges on demand over WebSocket, proxied by
//! `GET /api/media/local/{id}`.

use axum::{Router, http::StatusCode, response::Response, routing::post};

use crate::routes::rest::http_problem::problem_response;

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
    Router::new().route("/api/media/local", post(local_upload_disabled))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use http::{Request, StatusCode};
    use tower::ServiceExt as _;

    use super::router;

    #[tokio::test]
    async fn local_upload_is_always_gone() {
        let response = router()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/media/local")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::GONE);
        assert_eq!(
            response.headers()[axum::http::header::CONTENT_TYPE],
            "application/problem+json"
        );
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "type": "bakasync:problem:upload-disabled",
                "title": "Gone",
                "status": 410,
                "error": "upload-disabled",
            })
        );
    }
}
