# OIDC: provider client, flows, callback, link

Modules: `crates/auth/src/oidc/mod.rs`, `flow.rs`, `provider.rs`, `link.rs`,
`complete.rs`.

| Module | Dependencies |
| --- | --- |
| `oidc/mod.rs` | `reqwest` |
| `oidc/flow.rs` | `tower_sessions` |
| `oidc/provider.rs` | `oauth2` (`AsyncHttpClient`, `HttpClientError`, `HttpRequest`, `HttpResponse`), `openidconnect` (core client and metadata), `crate::oidc::oidc_client` |
| `oidc/link.rs` | `tower_sessions` |
| `oidc/complete.rs` | `openidconnect` (CSRF/nonce/PKCE), `tower_sessions`, `bakawatch_store::{Store, identities}`, `super::{flow, link, provider}`, `crate::{caller, local::flow::SignedIn, session}` |

All OIDC HTTP goes through a proxy-bypassing client (`no_proxy()`), never
through `HTTP(S)_PROXY` or the media upstream client. Discovery runs per login
(no metadata cache).

## `oidc/mod.rs`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `oidc_client` | `pub fn oidc_client() -> Result<reqwest::Client, reqwest::Error>` | `reqwest::Client::builder().no_proxy().build()`: clears the proxy list and disables the system proxy matcher. | Builds a TLS client (one connection pool). Fails only when the TLS backend cannot initialize. |

## `oidc/flow.rs` — config and pending-login session state

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `SESSION_STATE_KEY` | `const &str = "oidc_state"` (private) | Session key for the CSRF `state`. | — |
| `SESSION_NONCE_KEY` | `const &str = "oidc_nonce"` (private) | Session key for the `nonce`. | — |
| `SESSION_VERIFIER_KEY` | `const &str = "oidc_verifier"` (private) | Session key for the PKCE verifier. | — |
| `OidcConfig` | `#[derive(Debug, Clone)] pub struct` | `issuer`, `client_id`, `client_secret`, `redirect_url`, `enabled`. | — |
| `PendingLogin` | `#[derive(Debug, Clone, PartialEq, Eq)] pub struct` | `state`, `nonce`, `pkce_verifier`. | — |
| `save_pending` | `pub async fn save_pending(session: &Session, pending: &PendingLogin) -> Result<(), session::Error>` | Stores all three secrets in the session. A store failure denies the login (fail closed). | Three session writes. |
| `take_pending` | `pub async fn take_pending(session: &Session) -> Option<PendingLogin>` | Reads the three keys, removes them whether or not all are present, returns `Some` only for a complete set (one-time use). | Session reads + removes. |

## `oidc/provider.rs` — discovery, exchange, token verification

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `NoProxyAdapter` | `pub struct { pub client: reqwest::Client }` | `oauth2` HTTP adapter over the no-proxy client. | — |
| `NoProxyAdapter::new` | `pub fn new() -> Result<Self, reqwest::Error>` | Builds the shared no-proxy client. | TLS client build. |
| `impl AsyncHttpClient<'c> for NoProxyAdapter` | `fn call(&'c self, request: HttpRequest) -> Self::Future` | Executes the request, copies status, version and headers, reads the body. | Outbound HTTP request. Errors map to `HttpClientError`. |
| `OidcFailure` | `#[derive(Clone, Debug, PartialEq, Eq)] pub enum` | `BadConfig(&'static str)`, `Discovery(String)`, `Exchange(String)`, `MissingIdToken`, `Client(String)`, `InvalidToken(String)`. | — |
| `OidcFailure::code` | `pub fn code(&self) -> &'static str` | `oidc_misconfigured`, `oidc_unavailable`, `oidc_exchange_failed`, `oidc_missing_id_token`, `oidc_client_error`, `oidc_invalid_token`. | None. |
| `OidcFailure::detail` | `pub fn detail(&self) -> Option<&str>` | Log-safe detail: the config key, the transport/verify message, or `None` for `MissingIdToken`. No secrets. | None. |
| `DiscoveredClient` | `pub type = CoreClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointMaybeSet, EndpointMaybeSet>` | Client whose authorization endpoint is always set; token/userinfo endpoints are set when the provider metadata has them. | — |
| `discover_client` | `pub async fn discover_client(config: &OidcConfig, http: &NoProxyAdapter) -> Result<DiscoveredClient, OidcFailure>` | Parses the issuer (`BadConfig("OIDC_ISSUER")`), runs `CoreProviderMetadata::discover_async`, builds the client with client id/secret and redirect URL (`BadConfig("OIDC_REDIRECT_URL")`). | One discovery HTTP request; JWKS may be fetched lazily during verification. |
| `exchange_code_for_claims` | `pub async fn exchange_code_for_claims(client: &DiscoveredClient, http: &NoProxyAdapter, code: String, pkce_verifier: String, nonce_secret: &str) -> Result<(String, Option<String>), OidcFailure>` | Exchanges the code with the PKCE verifier, requires an ID token, verifies it (`id_token_verifier` + nonce), returns `(subject, preferred_username)`. Email is never read; lookup is by `(provider, sub)`. | Token-endpoint HTTP request; JWKS fetch on first verify. Errors: no token endpoint, exchange failure, missing token, invalid token. |

## `oidc/link.rs` — link target marker

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `SESSION_LINK_FOR_KEY` | `const &str = "oidc_link_for"` (private) | Session key for the pending link target. | — |
| `save_link_for` | `pub async fn save_link_for(session: &Session, uid: &str) -> Result<(), SessionError>` | Records the uid the next callback attaches to. | Session write. |
| `take_link_for` | `pub async fn take_link_for(session: &Session) -> Option<String>` | Reads and removes the marker (one-time, so a stale marker cannot turn a later login into a link). | Session read + remove. |

## `oidc/complete.rs` — callback completion, link, unlink, begin

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `CallbackInput` | `#[derive(Clone, Debug, Default, PartialEq, Eq)] pub struct` | `provider_error: bool`, `code: Option<String>`, `state: Option<String>`. | — |
| `CallbackSuccess` | `pub enum` | `SignedIn(SignedIn)` (plain login), `Linked(SignedIn)` (identity attached to the session's account). | — |
| `CallbackError` | `pub enum` | `ProviderRefused`, `MissingParams`, `NoPendingLogin`, `StateMismatch`, `Provider { failure, fallback }`, `Store`, `UsernameExhausted`, `AccountDisabled`, `SessionChanged`, `UnknownAccount`, `IdentityConflict`, `Session`. | — |
| `UnlinkError` | `pub enum` | `UnknownProvider`, `Unauthenticated`, `NotLinked`, `LastLoginMethod`, `Store`. | — |
| `complete_callback` | `pub async fn complete_callback(config: &OidcConfig, store: &Store, session: &Session, query: CallbackInput) -> Result<CallbackSuccess, CallbackError>` | Provider error → refused; missing code/state → `MissingParams`; takes the link marker (before the pending login, so a failed callback clears it); takes the pending login (one-time, removed even on a state mismatch); compares `state`; builds the adapter and discovers; exchanges the code and verifies the token; then either links the identity or finds/creates the account, refuses a disabled account, and logs the session in. | Provider discovery + token requests; session reads/writes; identity/account writes; session login (cycle id). |
| `link_identity` | `async fn link_identity(store, session, link_uid, sub) -> Result<SignedIn, CallbackError>` (private) | Requires the session to still belong to `link_uid` (`SessionChanged` otherwise), loads the account (`UnknownAccount` when gone), refuses disabled, then `link_identity("oidc", sub, uid)`. `Conflict` → `IdentityConflict`; `Linked`/`AlreadyLinked` → success. | SQL reads; identity write. |
| `begin_link` | `pub async fn begin_link(store: &Store, session: &Session) -> Result<(), CallbackError>` | Resolves the session account (`UnknownAccount` when anonymous) and saves it as the link target. | SQL read; session write. |
| `remember_pending` | `pub async fn remember_pending(session: &Session, pending: &PendingLogin) -> Result<(), session::Error>` | Re-export of `save_pending` (`remember_pending` is the name the API layer used historically). | Session write. |
| `unlink` | `pub async fn unlink(store: &Store, session: &Session, provider: &str) -> Result<(), UnlinkError>` | Only `"oidc"` is a known provider. Resolves the account, loads identities; not linked → `NotLinked`; no other method left (no password and no other identity) → `LastLoginMethod`; else removes the identity. | SQL reads; identity delete. |
| `BeginError` | `pub enum` | `Provider { failure, fallback }`, `Session`. | — |
| `begin_login` | `pub async fn begin_login(config: &OidcConfig, session: &Session) -> Result<String, BeginError>` | Builds the adapter and client (discovery), makes a PKCE S256 challenge, fresh `state` + `nonce`, saves the pending login, returns the authorize URL. | Discovery HTTP request; session write. |

## OIDC login sequence

```mermaid
sequenceDiagram
    participant B as browser
    participant API as "api::oidc_routes"
    participant CC as "complete"
    participant P as "provider"
    participant IdP as "identity provider"
    participant ST as Store
    participant S as "session"
    B->>API: GET /api/auth/oidc/login
    API->>CC: begin_login(config, session)
    CC->>P: discover_client(issuer)
    P->>IdP: GET /.well-known/openid-configuration
    IdP-->>P: metadata
    CC->>CC: PKCE S256, state, nonce
    CC->>S: save_pending(state, nonce, verifier)
    CC-->>API: authorize URL
    API-->>B: 302 Location
    B->>IdP: authorize + code_challenge
    IdP-->>B: redirect with code + state
    B->>API: GET /api/auth/oidc/callback?code&state
    API->>CC: complete_callback(config, store, session, input)
    CC->>S: take_link_for (none)
    CC->>S: take_pending
    CC->>CC: state == pending.state?
    CC->>P: discover_client + exchange_code_for_claims
    P->>IdP: POST token (code + verifier)
    IdP-->>P: id_token
    P->>P: verify signature, audience, issuer, expiry, nonce
    CC->>ST: find_or_create_account(sub, preferred_username)
    ST-->>CC: account
    alt account disabled
        CC-->>API: AccountDisabled
        API-->>B: 403 account_disabled
    else
        CC->>S: login_session(uid)
        CC-->>API: SignedIn
        API-->>B: 200 AuthUser + Set-Cookie
    end
```

## OIDC link sequence

```mermaid
sequenceDiagram
    participant B as "logged-in browser"
    participant API as "api::oidc_link"
    participant CC as "complete"
    participant IdP as "identity provider"
    participant ST as Store
    participant S as "session"
    B->>API: GET /api/auth/oidc/link
    API->>CC: begin_link(store, session)
    CC->>ST: session_account
    ST-->>CC: account
    CC->>S: save_link_for(uid)
    CC->>IdP: discovery + authorize URL (same begin_login)
    API-->>B: 302 Location
    B->>IdP: authorize
    IdP-->>B: redirect with code + state
    B->>API: GET /api/auth/oidc/callback?code&state
    API->>CC: complete_callback
    CC->>S: take_link_for -> link_uid
    CC->>S: take_pending + state check
    CC->>IdP: exchange code, verify id_token
    CC->>CC: link_identity(link_uid, sub)
    alt session uid changed
        CC-->>API: SessionChanged
        API-->>B: 401 session_changed
    else account gone
        CC-->>API: UnknownAccount
        API-->>B: 401 unauthenticated
    else identity linked elsewhere
        CC-->>API: IdentityConflict
        API-->>B: 409 identity_already_linked
    else linked or already linked
        CC->>ST: link_identity("oidc", sub, uid)
        CC-->>API: Linked(SignedIn)
        API-->>B: 200 AuthUser
    end
```

Unlink (`DELETE /api/auth/oidc/link`) refuses with `400 last_login_method` when
the account has no password and no other identity.
