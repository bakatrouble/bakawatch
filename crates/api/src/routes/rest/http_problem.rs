//! RFC 9457 problem details for HTTP error responses.
//!
//! Every non-2xx HTTP body the backend emits is built here, so the shape
//! lives in one place:
//!
//! - `Content-Type: application/problem+json`
//! - `type`: `bakasync:problem:<code>`, where `<code>` is the stable
//!   error code (percent-encoded only when it has characters a URN cannot
//!   carry; every code in the tree is plain ASCII and passes unchanged)
//! - `title`: the canonical reason phrase of the status
//! - `status`: the numeric status
//! - `detail`: the human message, omitted when the handler has none
//! - `error`: the same stable code as a string, kept for existing clients
//!
//! No other extension member is added by default. The one exception is the
//! owned-rooms `400` of account deletion, which carries its `rooms` list
//! through [`problem_response_with_members`] because the dialog reads it.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;

use crate::routes::rest::schema::problem::ProblemBody;

/// Media type of every problem body.
pub const PROBLEM_CONTENT_TYPE: &str = "application/problem+json";
/// Prefix of the RFC 9457 `type` URN; the stable code follows it.
pub const PROBLEM_TYPE_PREFIX: &str = "bakasync:problem:";

/// The `type` value for a stable code. Bytes outside the URI-safe set are
/// percent-encoded so the value stays a valid URI reference.
#[must_use]
pub fn problem_type(code: &str) -> String {
    let mut out = String::from(PROBLEM_TYPE_PREFIX);
    for byte in code.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("%{byte:02X}"));
        }
    }
    out
}

/// Stable code for a status that has no handler-specific code: the
/// canonical reason, lowercased, with spaces as underscores
/// (`413 Payload Too Large` becomes `payload_too_large`).
#[must_use]
pub fn status_code(status: StatusCode) -> String {
    status
        .canonical_reason()
        .unwrap_or("error")
        .to_ascii_lowercase()
        .replace(' ', "_")
}

/// Build a problem response with no extra headers.
#[must_use]
pub fn problem_response(status: StatusCode, code: &str, detail: Option<&str>) -> Response {
    problem_response_with_members(status, code, detail, &[], &HeaderMap::new())
}

/// Build a problem response and add `headers` (for example `Retry-After`).
/// The problem `Content-Type` always wins over any in `headers`.
#[must_use]
pub fn problem_response_with_headers(
    status: StatusCode,
    code: &str,
    detail: Option<&str>,
    headers: &HeaderMap,
) -> Response {
    problem_response_with_members(status, code, detail, &[], headers)
}

/// Build a problem response with extension members beyond `error` and add
/// `headers`. Use only where a client already reads the member; a member
/// named like an RFC 9457 member (`type`, `title`, `status`, `detail`,
/// `error`) is ignored. The fixed members come from the typed
/// [`ProblemBody`], so the wire shape matches every other problem response.
#[must_use]
pub fn problem_response_with_members(
    status: StatusCode,
    code: &str,
    detail: Option<&str>,
    members: &[(&str, Value)],
    headers: &HeaderMap,
) -> Response {
    let base = ProblemBody {
        ty: problem_type(code),
        title: status.canonical_reason().unwrap_or("Unknown").to_owned(),
        status: status.as_u16(),
        detail: detail.map(str::to_owned),
        error: code.to_owned(),
        rooms: None,
    };
    // `ProblemBody` is plain `String`/`u16`/`Option<String>` fields: derived
    // serialization into a JSON object cannot fail. The fallback is dead by
    // construction (kept infallible instead of panicking).
    let mut body = match serde_json::to_value(base) {
        Ok(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    for (name, value) in members {
        if !matches!(*name, "type" | "title" | "status" | "detail" | "error") {
            body.insert((*name).to_owned(), value.clone());
        }
    }
    let bytes = serde_json::to_vec(&body).unwrap_or_default();
    problem_response_from_bytes(status, bytes, headers)
}

/// Build a problem response from an already-typed body (for example the
/// owned-rooms [`ProblemBody`](crate::routes::rest::schema::problem::ProblemBody) with `rooms`).
/// The body serializes as-is with the problem `Content-Type`; `headers` are
/// added the same way as [`problem_response_with_headers`].
#[must_use]
pub fn problem_response_typed<T: Serialize>(
    status: StatusCode,
    body: &T,
    headers: &HeaderMap,
) -> Response {
    // All typed bodies used here are plain structs (see `ProblemBody`):
    // serialization cannot fail in practice; the empty-body fallback keeps
    // this infallible instead of panicking.
    let bytes = serde_json::to_vec(body).unwrap_or_default();
    problem_response_from_bytes(status, bytes, headers)
}

/// Assemble the response from serialized problem bytes and extra headers.
/// The problem `Content-Type` always wins over any in `headers`. Built by
/// direct field assignment (no builder `Result`): `status` is already a
/// `StatusCode` and the content type is a valid static, so this cannot fail.
fn problem_response_from_bytes(
    status: StatusCode,
    bytes: Vec<u8>,
    headers: &HeaderMap,
) -> Response {
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(PROBLEM_CONTENT_TYPE),
    );
    for (name, value) in headers {
        if name != header::CONTENT_TYPE {
            response.headers_mut().append(name.clone(), value.clone());
        }
    }
    response
}

/// Problem response for a status with no handler code; the code comes from
/// [`status_code`] and there is no detail.
#[must_use]
pub fn problem_for_status(status: StatusCode) -> Response {
    problem_response(status, &status_code(status), None)
}

/// Whether a response is already a problem body.
fn is_problem(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with(PROBLEM_CONTENT_TYPE))
}

/// Rewrite an error response that is not a problem body (axum's own
/// rejections, the 404 and 405 fallbacks, relayed upstream errors) into a
/// problem response. The status and headers are kept, the body is
/// dropped, and the code is [`status_code`] for the status. Success and
/// redirect responses pass through unchanged.
#[must_use]
pub fn normalize_error_response(response: Response) -> Response {
    let status = response.status();
    if !(status.is_client_error() || status.is_server_error()) || is_problem(response.headers()) {
        return response;
    }
    let (parts, _body) = response.into_parts();
    let mut headers = HeaderMap::new();
    for (name, value) in &parts.headers {
        if ![
            header::CONTENT_TYPE,
            header::CONTENT_LENGTH,
            header::CONTENT_ENCODING,
            header::TRANSFER_ENCODING,
        ]
        .contains(name)
        {
            headers.append(name.clone(), value.clone());
        }
    }
    problem_response_with_headers(status, &status_code(status), None, &headers)
}

/// Paths whose JSON body is a status report, not an error envelope. They
/// stay as they are when the health and readiness answer 503.
pub const PROBLEM_EXEMPT_PATHS: &[&str] = &["/api/health", "/api/ready"];

/// Outer middleware that runs [`normalize_error_response`] on every
/// response. `HEAD` answers stay bodiless, and paths in `exempt` pass
/// through (use [`PROBLEM_EXEMPT_PATHS`]). Install with
/// `middleware::from_fn_with_state(PROBLEM_EXEMPT_PATHS, problem_normalizer)`.
pub async fn problem_normalizer(
    State(exempt): State<&'static [&'static str]>,
    request: Request,
    next: Next,
) -> Response {
    let skip = request.method() == Method::HEAD || exempt.contains(&request.uri().path());
    let response = next.run(request).await;
    if skip {
        response
    } else {
        normalize_error_response(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use serde_json::json;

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
                "type": "bakasync:problem:room_not_found",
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
            "bakasync:problem:room_not_found"
        );
        assert_eq!(
            problem_type("Proxy token expired"),
            "bakasync:problem:Proxy%20token%20expired"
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
        let (status, headers, body) =
            parts(send(normalized_app(), Method::GET, "/plain").await).await;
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
}
