use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::Response;
use serde_json::{Value, json};

use bakawatch_api::routes::transport::problem::*;

async fn parts(response: Response) -> (StatusCode, HeaderMap, Value) {
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.expect("body reads");
    let value = serde_json::from_slice(&bytes).expect("body is JSON");
    (parts.status, parts.headers, value)
}

#[tokio::test]
async fn builder_sets_content_type_urn_title_status_and_error() {
    let response = problem_response(
        StatusCode::NOT_FOUND,
        "room_not_found",
        Some("no such room"),
    );
    let (status, headers, body) = parts(response).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(headers[header::CONTENT_TYPE], PROBLEM_CONTENT_TYPE);
    assert_eq!(
        body,
        json!({
            "type": "bakawatch:problem:room_not_found",
            "title": "Not Found",
            "status": 404,
            "detail": "no such room",
            "error": "room_not_found",
        })
    );
}

#[tokio::test]
async fn detail_is_omitted_when_absent() {
    let (_, _, body) = parts(problem_response(StatusCode::FORBIDDEN, "forbidden", None)).await;
    let object = body.as_object().expect("object");
    assert!(!object.contains_key("detail"));
    assert_eq!(object.len(), 4, "type, title, status, error only: {body}");
    assert_eq!(body["error"], "forbidden");
}

#[tokio::test]
async fn extra_headers_are_kept_and_content_type_is_fixed() {
    let mut headers = HeaderMap::new();
    headers.insert(header::RETRY_AFTER, "7".parse().unwrap());
    headers.insert(header::CONTENT_TYPE, "text/plain".parse().unwrap());
    let (_, out, _) = parts(problem_response_with_headers(
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_requests",
        None,
        &headers,
    ))
    .await;
    assert_eq!(out[header::RETRY_AFTER], "7");
    assert_eq!(out[header::CONTENT_TYPE], PROBLEM_CONTENT_TYPE);
}

#[tokio::test]
async fn extension_member_is_added_and_rfc_names_are_protected() {
    let members = [("rooms", json!(["a"])), ("title", json!("spoofed"))];
    let (_, _, body) = parts(problem_response_with_members(
        StatusCode::BAD_REQUEST,
        "owned_rooms",
        None,
        &members,
        &HeaderMap::new(),
    ))
    .await;
    assert_eq!(body["rooms"], json!(["a"]));
    assert_eq!(body["title"], "Bad Request");
}

#[test]
fn type_urn_encodes_only_unsafe_bytes() {
    assert_eq!(
        problem_type("room_not_found"),
        "bakawatch:problem:room_not_found"
    );
    assert_eq!(
        problem_type("Proxy token expired"),
        "bakawatch:problem:Proxy%20token%20expired"
    );
}

#[test]
fn status_code_derives_from_reason_phrase() {
    assert_eq!(
        status_code(StatusCode::PAYLOAD_TOO_LARGE),
        "payload_too_large"
    );
    assert_eq!(
        status_code(StatusCode::TOO_MANY_REQUESTS),
        "too_many_requests"
    );
}

#[tokio::test]
async fn status_only_helper_uses_derived_code() {
    let (status, _, body) = parts(problem_for_status(StatusCode::METHOD_NOT_ALLOWED)).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body["error"], "method_not_allowed");
    assert_eq!(body["title"], "Method Not Allowed");
    assert!(body.get("detail").is_none());
}

fn normalized_app() -> axum::Router {
    use axum::routing::get;
    axum::Router::new()
        .route("/plain", get(|| async { (StatusCode::NOT_FOUND, "nope") }))
        .route(
            "/api/health",
            get(|| async {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    axum::Json(json!({ "ok": false })),
                )
            }),
        )
        .route("/ok", get(|| async { "fine" }))
        .route(
            "/problem",
            get(|| async { problem_response(StatusCode::CONFLICT, "taken", None) }),
        )
        .layer(axum::middleware::from_fn_with_state(
            PROBLEM_EXEMPT_PATHS,
            problem_normalizer,
        ))
}

async fn send(app: axum::Router, method: Method, path: &str) -> Response {
    use tower::ServiceExt as _;
    app.oneshot(
        Request::builder()
            .method(method)
            .uri(path)
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn normalizer_rewrites_plain_errors_and_keeps_other_responses() {
    let (status, headers, body) = parts(send(normalized_app(), Method::GET, "/plain").await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(headers[header::CONTENT_TYPE], PROBLEM_CONTENT_TYPE);
    assert_eq!(body["error"], "not_found");
    assert_eq!(body["title"], "Not Found");

    let (_, _, body) = parts(send(normalized_app(), Method::GET, "/missing").await).await;
    assert_eq!(body["error"], "not_found", "unmatched path: {body}");

    let ok = send(normalized_app(), Method::GET, "/ok").await;
    assert_eq!(ok.status(), StatusCode::OK);
    assert_ne!(ok.headers()[header::CONTENT_TYPE], PROBLEM_CONTENT_TYPE);

    let (_, headers, body) = parts(send(normalized_app(), Method::GET, "/problem").await).await;
    assert_eq!(headers[header::CONTENT_TYPE], PROBLEM_CONTENT_TYPE);
    assert_eq!(body["error"], "taken");
}

#[tokio::test]
async fn normalizer_skips_head_and_exempt_health_report() {
    let head = send(normalized_app(), Method::HEAD, "/plain").await;
    assert_eq!(head.status(), StatusCode::NOT_FOUND);
    assert_ne!(head.headers()[header::CONTENT_TYPE], PROBLEM_CONTENT_TYPE);

    let (status, headers, body) =
        parts(send(normalized_app(), Method::GET, "/api/health").await).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(body, json!({ "ok": false }));
}
