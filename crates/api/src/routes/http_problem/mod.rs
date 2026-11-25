//! RFC 9457 problem details for HTTP error responses.
//!
//! Every non-2xx HTTP body the backend emits is built here, so the shape
//! lives in one place:
//!
//! - `Content-Type: application/problem+json`
//! - `type`: `bakawatch:problem:<code>`, where `<code>` is the stable
//!   error code (percent-encoded only when it has characters a URN cannot
//!   carry; every code in the tree is plain ASCII and passes unchanged)
//! - `title`: the canonical reason phrase of the status
//! - `status`: the numeric status
//! - `detail`: the human message, omitted when the handler has none
//! - `error`: the same stable code as a string
//!
//! No other extension member is added by default. The one exception is the
//! owned-rooms `400` of account deletion, which carries its `rooms` list
//! through [`problem_response_with_members`] because the dialog reads it.

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use problemdetails::Problem;
use serde::Serialize;
use serde_json::Value;

/// Media type of every problem body.
pub const PROBLEM_CONTENT_TYPE: &str = "application/problem+json";
/// Prefix of the RFC 9457 `type` URN; the stable code follows it.
pub const PROBLEM_TYPE_PREFIX: &str = "bakawatch:problem:";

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
/// `error`) is ignored.
#[must_use]
pub fn problem_response_with_members(
    status: StatusCode,
    code: &str,
    detail: Option<&str>,
    members: &[(&str, Value)],
    headers: &HeaderMap,
) -> Response {
    let mut problem = problemdetails::new(status)
        .with_type(problem_type(code))
        .with_title(status.canonical_reason().unwrap_or("Unknown"))
        .with_value("status", status.as_u16())
        .with_value("error", code);
    if let Some(detail) = detail {
        problem = problem.with_detail(detail);
    }
    for (name, value) in members {
        if !matches!(*name, "type" | "title" | "status" | "detail" | "error") {
            problem = problem.with_value(name, value.clone());
        }
    }
    problem_response_from_problem(problem, headers)
}

/// Build a problem response from a typed body (for example the owned-rooms
/// [`ProblemBody`](crate::routes::schema::problem::ProblemBody) with
/// `rooms`). Each top-level member of the serialized body becomes a problem
/// member; `headers` are added the same way as
/// [`problem_response_with_headers`].
#[must_use]
pub fn problem_response_typed<T: Serialize>(
    status: StatusCode,
    body: &T,
    headers: &HeaderMap,
) -> Response {
    let mut problem = problemdetails::new(status);
    // `ProblemBody` serializes to a JSON object; any other shape falls back
    // to a bodiless problem, which the caller never produces.
    if let Ok(Value::Object(members)) = serde_json::to_value(body) {
        for (name, value) in members {
            problem = problem.with_value(&name, value);
        }
    }
    problem_response_from_problem(problem, headers)
}

/// Turn a `problemdetails` value into the response. The problem
/// `Content-Type` always wins over any in `headers`.
fn problem_response_from_problem(problem: Problem, headers: &HeaderMap) -> Response {
    let mut response = problem.into_response();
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

/// Wrap a served router in [`problem_normalizer`] with the health exemptions.
/// Apply it outermost, after the SPA and OTLP merges, so it covers every
/// route the binary serves.
pub fn with_problem_layer(router: Router) -> Router {
    router.layer(axum::middleware::from_fn_with_state(
        PROBLEM_EXEMPT_PATHS,
        problem_normalizer,
    ))
}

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
