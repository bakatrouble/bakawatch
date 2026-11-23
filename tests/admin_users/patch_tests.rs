use super::*;

#[tokio::test]
async fn self_demote_and_self_disable_are_400() {
    let backend = fresh().await;
    let (admin_cookie, admin_uid) = admin(&backend, "Root").await;
    for body in [
        serde_json::json!({ "siteRole": "user" }),
        serde_json::json!({ "disabled": true }),
        serde_json::json!({ "siteRole": "user", "disabled": true }),
    ] {
        let (status, value) = request(
            test_app(backend.clone()),
            "PATCH",
            &format!("/api/admin/users/{admin_uid}"),
            Some(body),
            Some(&admin_cookie),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
        assert_eq!(value["error"], serde_json::json!("self_action_forbidden"));
    }
    let row = AccountStore::load_account(&backend.accounts, &admin_uid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.site_role, "admin");
    assert!(!row.disabled);
    assert_eq!(
        audit_entries(&backend).await,
        [] as [std::string::String; 0]
    );
}

#[tokio::test]
async fn disable_revokes_sessions_and_login_is_refused() {
    let backend = fresh().await;
    let sessions = ValkeySessionStore::new(backend.sessions.clone());
    let (cookie, sid, uid) = logged_in(&backend, "Dave").await;
    let (cookie2, sid2) = cookie_for(&backend, &uid).await;
    let (admin_cookie, _) = admin(&backend, "Root").await;
    let (status, body) = request(
        test_app(backend.clone()),
        "PATCH",
        &format!("/api/admin/users/{uid}"),
        Some(serde_json::json!({ "disabled": true })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["disabled"], serde_json::json!(true));
    // Both session records are gone and the index is empty.
    for dead in [&sid, &sid2] {
        let id: tower_sessions::session::Id = dead.parse().unwrap();
        assert!(sessions.load(&id).await.unwrap().is_none());
    }
    assert_eq!(
        PasswordStore::live_session_ids(&backend.accounts, &uid)
            .await
            .unwrap(),
        [] as [std::string::String; 0]
    );
    drop((cookie, cookie2));
    // A later login is refused with 403 (A01 behavior, verified here).
    let session = test_session(sessions.clone());
    let response = login(
        axum::extract::State(AuthState::new(
            backend.clone(),
            AuthConfig {
                local_auth_enabled: true,
                password_min_length: 12,
            },
        )),
        session,
        ClientIp(None),
        axum::Json(LoginRequest {
            username: "Dave".to_owned(),
            password: "anything".to_owned(),
        }),
    )
    .await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("body reads");
    let body: serde_json::Value = serde_json::from_slice(&bytes).expect("problem JSON");
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body["type"],
        serde_json::json!("bakawatch:problem:account_disabled")
    );
    assert_eq!(body["error"], serde_json::json!("account_disabled"));
    // The audit entry records the disable.
    let audit = audit_entries(&backend).await;
    assert_eq!(audit.len(), 1);
    let entry: serde_json::Value = serde_json::from_str(&audit[0]).unwrap();
    assert_eq!(entry["action"], serde_json::json!("admin.disable"));
    assert_eq!(entry["target"], serde_json::json!(uid));
}

#[tokio::test]
async fn enable_clears_disabled_with_audit() {
    let backend = fresh().await;
    let uid = register_user(&backend, "Erin", "hash").await;
    AdminBackend::set_disabled(&backend.admin, &uid, true)
        .await
        .unwrap();
    let (admin_cookie, admin_uid) = admin(&backend, "Root").await;
    let (status, body) = request(
        test_app(backend.clone()),
        "PATCH",
        &format!("/api/admin/users/{uid}"),
        Some(serde_json::json!({ "disabled": false })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["disabled"], serde_json::json!(false));
    let audit = audit_entries(&backend).await;
    assert_eq!(audit.len(), 1);
    let entry: serde_json::Value = serde_json::from_str(&audit[0]).unwrap();
    assert_eq!(entry["actor"], serde_json::json!(admin_uid));
    assert_eq!(entry["action"], serde_json::json!("admin.enable"));
    assert_eq!(entry["target"], serde_json::json!(uid));
}

#[tokio::test]
async fn no_op_patch_writes_no_audit() {
    let backend = fresh().await;
    let target = register_user(&backend, "Bob", "hash").await;
    let (admin_cookie, _) = admin(&backend, "Root").await;
    let (status, body) = request(
        test_app(backend.clone()),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "siteRole": "user", "disabled": false })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["siteRole"], serde_json::json!("user"));
    assert_eq!(
        audit_entries(&backend).await,
        [] as [std::string::String; 0]
    );
}

/// Live-store full cycle (list + patch + audit).
#[tokio::test]
async fn live_valkey_admin_list_and_disable() {
    use bakawatch_store::admin::AdminBackend as _;

    let store = bakawatch_store::test_helpers::live_store().await;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let name = format!("a07-admin-{stamp}");
    let uid =
        match bakawatch_store::accounts::register_account(&store.accounts, &name, "argon2id-hash")
            .await
            .expect("register")
        {
            RegisterOutcome::Created { uid } => uid,
            RegisterOutcome::NameTaken => panic!("fresh name taken"),
        };
    let rows = store.admin.list_accounts().await.expect("list");
    assert!(rows.iter().any(|row| row.uid == uid));
    AdminBackend::set_disabled(&store.admin, &uid, true)
        .await
        .expect("disable");
    let row = AccountStore::load_account(&store.accounts, &uid)
        .await
        .expect("load")
        .unwrap();
    assert!(row.disabled);
    AdminBackend::set_disabled(&store.admin, &uid, false)
        .await
        .expect("enable");
}
