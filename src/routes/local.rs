//! `POST /api/media/local`: always `410 upload-disabled` (T22, PLAN §2.2).
//!
//! Local media is never uploaded to the server. The providing browser keeps
//! the `File` and serves byte ranges on demand over WebSocket, proxied by
//! `GET /api/media/local/{id}`.

use axum::{Json, Router, http::StatusCode, routing::post};
use serde_json::{Value, json};

/// Gone: the provider browser holds the file; the server takes no upload.
#[utoipa::path(
    post,
    path = "/api/media/local",
    responses(
        (status = 410, description = "Uploads are disabled; the provider browser holds the file", body = serde_json::Value)
    )
)]
async fn local_upload_disabled() -> (StatusCode, Json<Value>) {
    (StatusCode::GONE, Json(json!({"error": "upload-disabled"})))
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
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value, serde_json::json!({"error": "upload-disabled"}));
    }
}
