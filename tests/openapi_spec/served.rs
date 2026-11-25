//! The served document: title and version, route paths, components,
//! problem errors, the session cookie scheme, and dangling refs.

use super::helpers::*;

#[tokio::test]
async fn openapi_yaml_serves_title_and_crate_version() {
    let doc = spec().await;
    assert_eq!(doc["info"]["title"], serde_json::json!("bakawatch"));
    assert_eq!(
        doc["info"]["version"],
        serde_json::json!(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(doc["openapi"], serde_json::json!("3.1.0"));
}

#[tokio::test]
async fn openapi_yaml_lists_every_route_table_path() {
    let doc = spec().await;
    let paths = doc["paths"].as_object().expect("paths must be an object");
    assert_eq!(paths.len(), EXPECTED_PATHS.len(), "unexpected path count");
    for path in EXPECTED_PATHS {
        assert!(paths.contains_key(*path), "missing path {path}");
    }
}

#[tokio::test]
async fn openapi_yaml_registers_request_and_response_components() {
    let doc = spec().await;
    let schemas = doc["components"]["schemas"]
        .as_object()
        .expect("components.schemas must be an object");
    assert_eq!(
        schemas.len(),
        EXPECTED_SCHEMAS.len(),
        "unexpected schema count: {}",
        serde_json::to_string_pretty(&doc["components"]["schemas"]).unwrap_or_default()
    );
    for name in EXPECTED_SCHEMAS {
        assert!(schemas.contains_key(*name), "missing schema {name}");
    }
    for name in WS_ONLY_SCHEMAS {
        assert!(
            !schemas.contains_key(*name),
            "WS type leaked into the HTTP document: {name}"
        );
    }
}

#[tokio::test]
async fn openapi_yaml_documents_problem_errors_with_the_real_content_type() {
    let doc = spec().await;
    let mut checked = 0;
    for (path, ops) in doc["paths"].as_object().expect("paths is an object") {
        // Health and readiness are problem-exempt: their 503 stays
        // `application/json` (see `PROBLEM_EXEMPT_PATHS`).
        let exempt = path == "/api/health" || path == "/api/ready";
        for (method, op) in ops.as_object().expect("path item is an object") {
            for (code, response) in op["responses"]
                .as_object()
                .expect("operation has responses")
            {
                let status: u16 = code.parse().unwrap_or(0);
                if status < 400 {
                    continue;
                }
                // HEAD answers carry status and headers only: handler-level
                // errors are bare statuses (the problem normalizer skips HEAD),
                // so no error response declares a body.
                if method == "head" {
                    assert!(
                        response.get("content").is_none(),
                        "{method} {path} {code} must be bodiless"
                    );
                    continue;
                }
                let content = response["content"]
                    .as_object()
                    .unwrap_or_else(|| panic!("{method} {path} {code} has no content"));
                if exempt {
                    assert!(
                        content.contains_key("application/json")
                            && !content.contains_key("application/problem+json"),
                        "{method} {path} {code} must stay a plain JSON report"
                    );
                    continue;
                }
                assert_eq!(
                    content.keys().collect::<Vec<_>>(),
                    ["application/problem+json"],
                    "{method} {path} {code} must be a problem body"
                );
                let reference = content["application/problem+json"]["schema"]["$ref"]
                    .as_str()
                    .unwrap_or_else(|| panic!("{method} {path} {code} has no schema $ref"));
                assert!(
                    reference == "#/components/schemas/ProblemBody",
                    "{method} {path} {code} references the real problem shape: {reference}"
                );
                checked += 1;
            }
        }
    }
    assert!(
        checked > 30,
        "expected dozens of problem responses, saw {checked}"
    );
}

#[tokio::test]
async fn openapi_yaml_names_the_session_cookie_scheme_and_its_use() {
    let doc = spec().await;
    let scheme = &doc["components"]["securitySchemes"]["sessionCookie"];
    assert_eq!(scheme["type"], serde_json::json!("apiKey"));
    assert_eq!(scheme["in"], serde_json::json!("cookie"));
    assert_eq!(scheme["name"], serde_json::json!("bakawatch_session"));
    let description = scheme["description"]
        .as_str()
        .expect("the scheme has a description");
    assert!(
        description.contains("anonymous"),
        "the scheme description names the anonymous alternative: {description}"
    );
    // A protected operation requires the scheme; a public one opts out.
    assert_eq!(
        doc["paths"]["/api/me/rooms"]["get"]["security"],
        serde_json::json!([{"sessionCookie": []}])
    );
    assert_eq!(
        doc["paths"]["/api/health"]["get"]["security"],
        serde_json::json!([])
    );
    // A room mutation that accepts the anonymous identity pair lists the
    // empty requirement as its alternative.
    assert_eq!(
        doc["paths"]["/api/rooms/{id}"]["delete"]["security"],
        serde_json::json!([{"sessionCookie": []}, {}])
    );
    // Every operation says which it is.
    for (path, ops) in doc["paths"].as_object().expect("paths is an object") {
        for (method, op) in ops.as_object().expect("path item is an object") {
            assert!(
                op.get("security").is_some(),
                "{method} {path} states its security"
            );
        }
    }
}

#[tokio::test]
async fn openapi_yaml_has_no_dangling_refs() {
    fn walk(value: &serde_json::Value, refs: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, child) in map {
                    if key == "$ref"
                        && let Some(target) = child.as_str()
                    {
                        refs.push(target.to_owned());
                    } else {
                        walk(child, refs);
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    walk(item, refs);
                }
            }
            _ => {}
        }
    }
    let doc = spec().await;
    let mut refs = Vec::new();
    walk(&doc, &mut refs);
    assert!(!refs.is_empty(), "the document should reference schemas");
    for reference in refs {
        let pointer = reference
            .strip_prefix('#')
            .unwrap_or_else(|| panic!("non-local ref: {reference}"));
        assert!(doc.pointer(pointer).is_some(), "dangling ref: {reference}");
    }
}
