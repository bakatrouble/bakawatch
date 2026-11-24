//! `GET /api/auth/policy` reports the password minimum the server enforces,
//! so the frontend can validate with the same number.

use super::harness as h;

#[tokio::test]
async fn policy_reports_the_enforced_minimum() {
    let e2e = h::spawn(true).await;
    let response = e2e
        .client
        .get(format!("{}/api/auth/policy", e2e.http_base))
        .send()
        .await
        .expect("policy request");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = response.json().await.expect("json body");
    // The harness keeps the default AUTH__PASSWORD_MIN_LENGTH (12).
    assert_eq!(body["passwordMinLength"], 12);
}
