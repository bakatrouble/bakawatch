use super::*;

/// Live register → login → logout over SQL + Valkey. Ignored by default;
/// run with:
/// `VALKEY_TEST_URL=redis://127.0.0.1:<free port> cargo test -- --ignored`
/// (start Valkey with
/// `docker run -d --rm -p 127.0.0.1:<free port>:6379 valkey/valkey:9.1-alpine`,
/// then `docker stop <id>`).
///
/// Accounts live in SQL like production (fresh temp database per run);
/// the session layer and the login throttle still run on live Valkey.
#[tokio::test]
async fn live_valkey_register_login_logout() {
    use bakawatch_api::session::layer::session_layer;
    use bakawatch_store::accounts::AccountRepo as _;

    let store = bakawatch_store::test_helpers::live_store().await;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos()
        % 1_000_000_000_000;
    let username = format!("a01u{stamp:012}");
    let state = AuthState::new(store.clone(), enabled_config());
    let layer = session_layer(&store.sessions, Some("sync.example.com"));
    let app = axum::Router::new().nest("/api", router(state)).layer(layer);

    let (status, reg_headers, body) = post(
        app.clone(),
        "/api/auth/register",
        serde_json::json!({ "username": username, "password": "live-valkey-pw-1" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let uid = body["uid"].as_str().unwrap().to_owned();

    // Duplicate claim loses, any case.
    let (status, _, body) = post(
        app.clone(),
        "/api/auth/register",
        serde_json::json!({ "username": username.to_uppercase(), "password": "live-valkey-pw-1" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], serde_json::json!("username_taken"));

    // Wrong password is uniform; login works case-insensitively.
    let (status, _, body) = post(
        app.clone(),
        "/api/auth/login",
        serde_json::json!({ "username": username, "password": "nope-wrong-pw-2" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("invalid_credentials"));

    let (status, headers, body) = post(
        app.clone(),
        "/api/auth/login",
        serde_json::json!({ "username": username.to_uppercase(), "password": "live-valkey-pw-1" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["uid"], serde_json::json!(uid));
    let cookie = session_cookie(&headers);

    let (status, _, body) = post(
        app.clone(),
        "/api/auth/logout",
        serde_json::json!({}),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));

    // Cleanup: the SQL account plus both session records (throttle
    // counters expire on their own).
    store
        .accounts
        .delete_account(&uid)
        .await
        .expect("cleanup account");
    let reg_id = session_id(&session_cookie(&reg_headers));
    let login_id = session_id(&session_cookie(&headers));
    store
        .sessions
        .delete_key(&format!("session:{reg_id}"))
        .await
        .unwrap();
    store
        .sessions
        .delete_key(&format!("session:{login_id}"))
        .await
        .unwrap();
}
