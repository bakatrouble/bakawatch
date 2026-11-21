use super::*;

#[tokio::test]
async fn no_session_get_is_401() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    backend.register("Alice", "hash").await;
    let (status, body) = request(
        test_app(backend, &sessions),
        "GET",
        "/api/admin/users",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("unauthenticated"));
}

#[tokio::test]
async fn non_admin_get_is_403() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let (cookie, _, _) = logged_in(&backend, &sessions, "Alice").await;
    let (status, body) = request(
        test_app(backend, &sessions),
        "GET",
        "/api/admin/users",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], serde_json::json!("forbidden"));
}

#[tokio::test]
async fn non_admin_patch_is_403() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let (cookie, _, _) = logged_in(&backend, &sessions, "Alice").await;
    let target = backend.register("Bob", "hash").await;
    let (status, body) = request(
        test_app(backend, &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "siteRole": "admin" })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], serde_json::json!("forbidden"));
}

#[tokio::test]
async fn no_session_patch_is_401() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let target = backend.register("Bob", "hash").await;
    let (status, body) = request(
        test_app(backend, &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "disabled": true })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("unauthenticated"));
}
