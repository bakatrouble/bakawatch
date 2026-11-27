//! Fake OIDC identity provider for integration tests.
//!
//! Behind the `test-helpers` feature so release builds never contain it.
//! The fake speaks just enough OIDC for the real flow: discovery, JWKS
//! (empty — the ID token uses HS256, verified against the client secret
//! per the spec), and a token endpoint that mints an HS256 ID token
//! carrying the pending `nonce`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helper: panics on setup failure are the failure report"
)]

use std::sync::{Arc, Mutex};

use axum::extract::State as AxumState;
use axum::response::Json as AxumJson;
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit as _, Mac as _};
use serde_json::{Value, json};
use sha2::Sha256;

/// Test client id accepted by the fake IdP.
pub const CLIENT_ID: &str = "test-client";
/// Test client secret the fake IdP signs HS256 tokens with.
pub const CLIENT_SECRET: &str = "test-secret";

/// Mutable fake-IdP knobs, shared with the token handler.
#[derive(Debug, Clone, Default)]
pub struct FakeIdp {
    /// Shared mutable state.
    pub inner: Arc<Mutex<FakeIdpInner>>,
}

/// Mutable fake-IdP state.
#[derive(Debug, Default)]
pub struct FakeIdpInner {
    /// Issuer base URL (set once the listener port is known).
    pub issuer: String,
    /// Token subject for the next mint.
    pub sub: String,
    /// `preferred_username` claim for the next mint, if any.
    pub preferred_username: Option<String>,
    /// Pending `nonce` copied from the app session after login.
    pub nonce: Option<String>,
}

/// `GET /.well-known/openid-configuration`.
async fn discovery(AxumState(idp): AxumState<FakeIdp>) -> AxumJson<Value> {
    let base = idp.inner.lock().unwrap().issuer.clone();
    AxumJson(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/authorize"),
        "token_endpoint": format!("{base}/token"),
        "userinfo_endpoint": format!("{base}/userinfo"),
        "jwks_uri": format!("{base}/jwks"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["HS256"],
    }))
}

/// `GET /jwks`: empty — HS256 verification uses the client secret.
async fn jwks() -> AxumJson<Value> {
    AxumJson(json!({ "keys": [] }))
}

/// `POST /token`: mint an HS256 ID token for the configured subject.
async fn token(AxumState(idp): AxumState<FakeIdp>) -> AxumJson<Value> {
    let inner = idp.inner.lock().unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut claims = serde_json::Map::new();
    claims.insert("iss".to_owned(), json!(inner.issuer));
    claims.insert("aud".to_owned(), json!(CLIENT_ID));
    claims.insert("sub".to_owned(), json!(inner.sub));
    claims.insert("iat".to_owned(), json!(now));
    claims.insert("exp".to_owned(), json!(now + 3600));
    if let Some(nonce) = &inner.nonce {
        claims.insert("nonce".to_owned(), json!(nonce));
    }
    if let Some(name) = &inner.preferred_username {
        claims.insert("preferred_username".to_owned(), json!(name));
    }
    let jwt = hs256_jwt(CLIENT_SECRET, &Value::Object(claims));
    AxumJson(json!({
        "access_token": "fake-access-token",
        "token_type": "Bearer",
        "expires_in": 3600,
        "id_token": jwt,
    }))
}

/// Mint an HS256 JWT for `claims` with `secret`.
#[must_use]
pub fn hs256_jwt(secret: &str, claims: &Value) -> String {
    let b64 = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes);
    let signing_input = format!(
        "{}.{}",
        b64(br#"{"alg":"HS256","typ":"JWT"}"#),
        b64(claims.to_string().as_bytes())
    );
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key");
    mac.update(signing_input.as_bytes());
    format!("{signing_input}.{}", b64(&mac.finalize().into_bytes()))
}

impl FakeIdp {
    /// Spawn the fake IdP on 127.0.0.1:0; returns its issuer base URL.
    pub async fn spawn_idp(self) -> String {
        let app = axum::Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/jwks", get(jwks))
            .route("/token", post(token))
            .with_state(self.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        self.inner.lock().unwrap().issuer.clone_from(&base);
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        base
    }
}
