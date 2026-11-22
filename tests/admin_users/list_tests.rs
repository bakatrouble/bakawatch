use super::*;

#[tokio::test]
async fn list_returns_sorted_rows_with_login_methods() {
    let (_valkey, backend) = fresh().await;
    let sessions = MemoryStore::default();
    register_user(&backend, "Zara", "argon2id-hash").await;
    register_user(&backend, "amy", "argon2id-hash").await;
    register_user(&backend, "Mike", "").await;
    let (admin_cookie, _) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "GET",
        "/api/admin/users",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let names: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["username"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["amy", "Mike", "Root", "Zara"]);
    for row in body.as_array().unwrap() {
        for key in [
            "createdAt",
            "disabled",
            "id",
            "loginMethods",
            "siteRole",
            "username",
        ] {
            assert!(row.get(key).is_some(), "missing {key} in {row}");
        }
    }
    let amy = &body[0];
    assert_eq!(amy["loginMethods"], serde_json::json!(["local"]));
    assert_eq!(amy["siteRole"], serde_json::json!("user"));
    assert_eq!(amy["disabled"], serde_json::json!(false));
    let mike = &body[1];
    assert_eq!(mike["loginMethods"], serde_json::json!([]));
    let root = &body[2];
    assert_eq!(root["siteRole"], serde_json::json!("admin"));
}

#[tokio::test]
async fn list_paginates_with_limit_and_offset() {
    let (_valkey, backend) = fresh().await;
    let sessions = MemoryStore::default();
    for name in ["ann", "bob", "cat", "dan", "eve"] {
        register_user(&backend, name, "hash").await;
    }
    let (admin_cookie, _) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "GET",
        "/api/admin/users?limit=2&offset=1",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let names: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["username"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["bob", "cat"]);
    // Past the end is an empty list, not an error.
    let (status, body) = request(
        test_app(backend, &sessions),
        "GET",
        "/api/admin/users?limit=2&offset=99",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, serde_json::json!([]));
}

#[tokio::test]
async fn promote_and_demote_roundtrip_with_audit() {
    let (_valkey, backend) = fresh().await;
    let sessions = MemoryStore::default();
    let target = register_user(&backend, "Bob", "hash").await;
    let (admin_cookie, admin_uid) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "siteRole": "admin" })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["siteRole"], serde_json::json!("admin"));
    assert_eq!(body["id"], serde_json::json!(target));
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "siteRole": "user" })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["siteRole"], serde_json::json!("user"));
    let audit = audit_entries(&backend).await;
    assert_eq!(audit.len(), 2);
    for (entry, action) in audit.iter().zip(["admin.set_role", "admin.set_role"]) {
        let entry: serde_json::Value = serde_json::from_str(entry).unwrap();
        assert_eq!(entry["actor"], serde_json::json!(admin_uid));
        assert_eq!(entry["action"], serde_json::json!(action));
        assert_eq!(entry["target"], serde_json::json!(target));
        assert!(entry["time"].as_u64().is_some());
    }
}

#[tokio::test]
async fn invalid_site_role_is_400_without_audit() {
    let (_valkey, backend) = fresh().await;
    let sessions = MemoryStore::default();
    let target = register_user(&backend, "Bob", "hash").await;
    let (admin_cookie, _) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "siteRole": "superuser" })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], serde_json::json!("invalid_site_role"));
    assert_eq!(
        audit_entries(&backend).await,
        [] as [std::string::String; 0]
    );
    let row = backend.load_account(&target).await.unwrap().unwrap();
    assert_eq!(row.site_role, "user");
}

#[tokio::test]
async fn unknown_uid_is_404() {
    let (_valkey, backend) = fresh().await;
    let sessions = MemoryStore::default();
    let (admin_cookie, _) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        "/api/admin/users/no-such-uid",
        Some(serde_json::json!({ "disabled": true })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], serde_json::json!("user_not_found"));
    assert_eq!(
        audit_entries(&backend).await,
        [] as [std::string::String; 0]
    );
}
