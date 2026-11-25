use axum::body::Body;
use http::{Request, StatusCode};
use tower::ServiceExt as _;

use bakawatch_api::routes::local::router;

#[tokio::test]
async fn local_upload_is_always_gone() {
    let response = router()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/media/local")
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
            "type": "bakawatch:problem:upload-disabled",
            "title": "Gone",
            "status": 410,
            "error": "upload-disabled",
        })
    );
}
