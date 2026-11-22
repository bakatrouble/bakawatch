use super::*;

#[tokio::test]
async fn no_session_get_is_401() {
    let backend = fresh().await;
    register_user(&backend, "Alice", "hash").await;
    let (status, body) = request(test_app(backend), "GET", "/api/admin/users", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("unauthenticated"));
}

#[tokio::test]
async fn non_admin_get_is_403() {
    let backend = fresh().await;
    let (cookie, _, _) = logged_in(&backend, "Alice").await;
    let (status, body) = request(
        test_app(backend),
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
    let backend = fresh().await;
    let (cookie, _, _) = logged_in(&backend, "Alice").await;
    let target = register_user(&backend, "Bob", "hash").await;
    let (status, body) = request(
        test_app(backend),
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
    let backend = fresh().await;
    let target = register_user(&backend, "Bob", "hash").await;
    let (status, body) = request(
        test_app(backend),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "disabled": true })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("unauthenticated"));
}
