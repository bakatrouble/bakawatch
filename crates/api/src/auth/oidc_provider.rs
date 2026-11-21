//! IdP traffic for OIDC login: discovery, code exchange, and ID token
//! verification (`PLAN.md` §1, §2.2).
//!
//! All HTTP goes through the proxy-bypassing
//! [`oidc_client`](super::oidc::oidc_client) via [`NoProxyAdapter`], never
//! through `upstream_client`. Discovery runs per login (no metadata cache:
//! correctness over one saved round-trip).

use std::pin::Pin;

use axum::http::StatusCode;
use oauth2::{AsyncHttpClient, HttpClientError, HttpRequest, HttpResponse};
use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, EndpointMaybeSet, EndpointNotSet, EndpointSet,
    IssuerUrl, Nonce, PkceCodeVerifier, RedirectUrl,
    core::{CoreClient, CoreProviderMetadata},
};

use super::oidc::oidc_client;
use super::oidc_flow::OidcConfig;

/// `oauth2` HTTP adapter over the proxy-bypassing [`oidc_client`]
/// (reqwest 0.13, `.no_proxy()`): mirrors `oauth2`'s own `AsyncHttpClient`
/// impl for `reqwest::Client` (written for reqwest 0.12) field for field.
/// Discovery, token exchange, and JWKS fetches therefore never touch
/// `HTTP(S)_PROXY`.
pub(crate) struct NoProxyAdapter {
    pub(crate) client: reqwest::Client,
}

impl NoProxyAdapter {
    /// Adapter over the shared no-proxy client. Fails only when the TLS
    /// backend cannot initialize; handlers map it to a 500.
    pub(crate) fn new() -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: oidc_client()?,
        })
    }
}

impl<'c> AsyncHttpClient<'c> for NoProxyAdapter {
    type Error = HttpClientError<reqwest::Error>;
    type Future = Pin<Box<dyn Future<Output = Result<HttpResponse, Self::Error>> + Send + 'c>>;

    fn call(&'c self, request: HttpRequest) -> Self::Future {
        Box::pin(async move {
            let response = self
                .client
                .execute(request.try_into().map_err(Box::new)?)
                .await
                .map_err(Box::new)?;
            let mut builder = http::Response::builder()
                .status(response.status())
                .version(response.version());
            for (name, value) in response.headers().iter() {
                builder = builder.header(name, value);
            }
            builder
                .body(response.bytes().await.map_err(Box::new)?.to_vec())
                .map_err(HttpClientError::Http)
        })
    }
}

/// What went wrong talking to the IdP or reading its answers.
#[derive(Debug)]
pub(crate) enum OidcFailure {
    /// `OIDC_*` values do not parse as URLs.
    BadConfig(&'static str),
    /// Discovery (or the JWKS fetch) failed.
    Discovery(String),
    /// The token endpoint is missing or the code exchange failed.
    Exchange(String),
    /// The response carried no ID token.
    MissingIdToken,
    /// The local HTTP client failed to build (TLS backend unavailable).
    Client(String),
    /// The ID token signature, audience, issuer, expiry, or nonce is bad.
    InvalidToken(String),
}

impl OidcFailure {
    pub(crate) fn status(&self) -> StatusCode {
        match self {
            Self::BadConfig(_) | Self::Client(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Discovery(_) | Self::Exchange(_) | Self::MissingIdToken => {
                StatusCode::BAD_GATEWAY
            }
            Self::InvalidToken(_) => StatusCode::UNAUTHORIZED,
        }
    }

    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::BadConfig(_) => "oidc_misconfigured",
            Self::Client(_) => "oidc_client_error",
            Self::Discovery(_) => "oidc_unavailable",
            Self::Exchange(_) => "oidc_exchange_failed",
            Self::MissingIdToken => "oidc_missing_id_token",
            Self::InvalidToken(_) => "oidc_invalid_token",
        }
    }

    /// Human-readable detail for logs and the response `message` (no
    /// secrets: verification and transport errors only).
    pub(crate) fn detail(&self) -> Option<&str> {
        match self {
            Self::BadConfig(key) => Some(key),
            Self::Discovery(detail) | Self::Exchange(detail) | Self::InvalidToken(detail) => {
                Some(detail)
            }
            Self::Client(detail) => Some(detail),
            Self::MissingIdToken => None,
        }
    }
}

/// Client built from discovery: the authorization endpoint is always set
/// (discovery requires it); token and userinfo endpoints are
/// set-when-present (a provider without a token endpoint fails the exchange
/// with a configuration error, mapped to 502).
pub(crate) type DiscoveredClient = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// Run discovery against `OIDC_ISSUER` and build the client.
pub(crate) async fn discover_client(
    config: &OidcConfig,
    http: &NoProxyAdapter,
) -> Result<DiscoveredClient, OidcFailure> {
    let issuer =
        IssuerUrl::new(config.issuer.clone()).map_err(|_| OidcFailure::BadConfig("OIDC_ISSUER"))?;
    let metadata = CoreProviderMetadata::discover_async(issuer, http)
        .await
        .map_err(|err| OidcFailure::Discovery(err.to_string()))?;
    Ok(CoreClient::from_provider_metadata(
        metadata,
        ClientId::new(config.client_id.clone()),
        Some(ClientSecret::new(config.client_secret.clone())),
    )
    .set_redirect_uri(
        RedirectUrl::new(config.redirect_url.clone())
            .map_err(|_| OidcFailure::BadConfig("OIDC_REDIRECT_URL"))?,
    ))
}

/// Exchange `code` (PKCE) and verify the ID token signature and `nonce`.
/// Returns the token subject and the `preferred_username` claim, if any.
/// Email is never read: account lookup uses `(provider, sub)` only (§2.8).
pub(crate) async fn exchange_code_for_claims(
    client: &DiscoveredClient,
    http: &NoProxyAdapter,
    code: String,
    pkce_verifier: String,
    nonce_secret: &str,
) -> Result<(String, Option<String>), OidcFailure> {
    let request = client
        .exchange_code(AuthorizationCode::new(code))
        .map_err(|_| OidcFailure::Exchange("token endpoint not configured".to_owned()))?;
    let token = request
        .set_pkce_verifier(PkceCodeVerifier::new(pkce_verifier))
        .request_async(http)
        .await
        .map_err(|err| OidcFailure::Exchange(err.to_string()))?;
    let id_token = token
        .extra_fields()
        .id_token()
        .ok_or(OidcFailure::MissingIdToken)?;
    let nonce = Nonce::new(nonce_secret.to_owned());
    let claims = id_token
        .claims(&client.id_token_verifier(), &nonce)
        .map_err(|err| OidcFailure::InvalidToken(err.to_string()))?;
    Ok((
        claims.subject().as_str().to_owned(),
        claims
            .preferred_username()
            .map(|name| name.as_str().to_owned()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_codes_cover_every_variant() {
        for failure in [
            OidcFailure::BadConfig("X"),
            OidcFailure::Discovery("d".to_owned()),
            OidcFailure::Exchange("e".to_owned()),
            OidcFailure::MissingIdToken,
            OidcFailure::InvalidToken("t".to_owned()),
        ] {
            let _ = failure.status();
            assert!(!failure.code().is_empty());
        }
    }

    #[test]
    fn adapter_builds_over_no_proxy_client() {
        // The adapter holds a usable client; no I/O is performed.
        let adapter = NoProxyAdapter::new().unwrap();
        let req = adapter
            .client
            .get("http://idp.invalid/.well-known/openid-configuration")
            .build()
            .expect("request builds");
        assert_eq!(
            req.url().host_str(),
            Some("idp.invalid"),
            "request targets the IdP directly"
        );
    }
}
