# OIDC endpoints

`GET /api/auth/oidc/login`, `GET /api/auth/oidc/callback`, `GET /api/auth/oidc/link`,
`DELETE /api/auth/oidc/link`.

All four are mounted under the session layer and answer `404 oidc_disabled`
("OpenID Connect login is not configured") when
`AuthArgs::oidc_enabled()` is false. OIDC is enabled only when `AUTH__OIDC_ISSUER`,
`AUTH__OIDC_CLIENT_ID`, `AUTH__OIDC_CLIENT_SECRET`, and `AUTH__OIDC_REDIRECT_URL` are all
non-empty; a partial set is not a startup error, it just leaves the routes disabled.

Config is copied once into `OidcConfig` by
`crates/api/src/routes/auth/oidc.rs:oidc_config`. The state struct is
`OidcState { store, config }`.

Provider traffic goes through `NoProxyAdapter` (`crates/auth/src/oidc/provider.rs`), a
reqwest client built with `.no_proxy()` (`crates/auth/src/oidc/mod.rs:oidc_client`), so
discovery, token exchange, and JWKS fetches never use `HTTP(S)_PROXY`. Discovery runs on
every login; there is no metadata cache.

Failure mapping (`failure_status` in `crates/api/src/routes/auth/oidc.rs`):
`BadConfig` and `Client` → `500`; `Discovery`, `Exchange`, `MissingIdToken` → `502`;
`InvalidToken` → `401`. Each maps to a stable code via `OidcFailure::code()`:
`oidc_misconfigured`, `oidc_client_error`, `oidc_unavailable`, `oidc_exchange_failed`,
`oidc_missing_id_token`, `oidc_invalid_token`.

Session state used by the flow (all in the `bakawatch_session` record):

| Key | Written by | Read/consumed by |
|-----|-----------|------------------|
| `oidc_state` | `flow::save_pending` | `flow::take_pending` (callback, one-time) |
| `oidc_nonce` | `flow::save_pending` | `flow::take_pending` |
| `oidc_verifier` | `flow::save_pending` | `flow::take_pending` (PKCE) |
| `oidc_link_for` | `link::save_link_for` | `link::take_link_for` (callback, one-time) |
| `uid` | `login_session` | every session lookup |

---

## GET /api/auth/oidc/login

- **Auth**: anonymous. **Rate limit**: none.
- **Request**: none. **Responses**: `302` with `Location` = the IdP authorize URL.
  Problems: `404 oidc_disabled`, `500 internal_error` (session unwritable),
  `500 oidc_client_error`/`500 oidc_misconfigured` (HTTP client or config), `502
  oidc_unavailable` (discovery failed, or the authorize URL is not a valid header value).
- Handler chain: `crates/api/src/routes/auth/oidc.rs:login` →
  `begin_authorize` → `crates/auth/src/oidc/complete.rs:begin_login`:
  1. build `NoProxyAdapter` and run `discover_client` against `OIDC_ISSUER`;
  2. `PkceCodeChallenge::new_random_sha256`, random `CsrfToken` (state) and `Nonce`;
  3. `save_pending(session, PendingLogin)` stores the three secrets;
  4. return `auth_url.to_string()`, which `redirect_response` puts in a `302 Location`.
- Store: session record only (three keys). No SQL, no fan-out.
- Web: `web/app/api/http/auth.ts:startOidcLogin` does a full-page
  `window.location.assign(API_BASE + '/api/auth/oidc/login')`; triggered from
  `web/app/components/auth/LoginForm.vue` and `RegisterForm.vue` ("Continue with OIDC").
  It is a navigation, not a fetch, because the answer is a redirect.

```mermaid
sequenceDiagram
  autonumber
  participant B as Browser
  participant A as API oidc login
  participant P as IdP
  participant S as Session store
  B->>A: GET /api/auth/oidc/login
  A->>P: discovery at OIDC_ISSUER
  P-->>A: provider metadata
  A->>A: PKCE S256 plus state and nonce
  A->>S: save oidc_state oidc_nonce oidc_verifier
  A-->>B: 302 Location authorize URL
  B->>P: authorize request
```

---

## GET /api/auth/oidc/callback

Finishes a login or an identity link, depending on whether `oidc_link_for` was set.

- **Auth**: anonymous request; the session must hold the pending login.
- **Rate limit**: none.
- **Query**: `CallbackQuery {code?, state?, error?}`.
- **Responses**: `200 AuthUser {uid, username, siteRole}` (a plain JSON body, not a
  redirect, for both login and link). Problems: `400 invalid_request` (missing `code` or
  `state`), `400 invalid_state` (no pending login, or state mismatch), `401
  oidc_provider_error` (the IdP sent `error`), `401 session_changed` (link target no longer
  the session's account), `401 unauthenticated` (link target account gone), `401
  oidc_invalid_token` (bad ID-token signature, audience, issuer, expiry, or nonce), `403
  account_disabled`, `409 identity_already_linked`, `404 oidc_disabled`, `500 internal_error`
  (store/session failure, username exhaustion), `502` (discovery, code exchange, or no ID
  token in the answer).

Handler chain: `crates/api/src/routes/auth/oidc.rs:callback` builds `CallbackInput
{provider_error: query.error.is_some(), code, state}` and calls
`crates/auth/src/oidc/complete.rs:complete_callback`:

1. `provider_error` → `ProviderRefused`.
2. Missing `code` or `state` → `MissingParams`.
3. `take_link_for(session)` first (one-time, removed even if the state check fails), then
   `take_pending(session)`; no pending → `NoPendingLogin`; `pending.state != state` →
   `StateMismatch`.
4. `discover_client` + `exchange_code_for_claims`: code exchange with the PKCE verifier,
   ID-token verification (signature, audience, issuer, expiry) and `nonce` check; returns
   `(sub, preferred_username)`.
5. Link branch (`link_for_uid` present) → `link_identity`: the session's `uid` must still be
   `link_for_uid`; the account must exist and not be disabled;
   `store.identities.link_identity("oidc", sub, uid)` → `Conflict` is
   `identity_already_linked`, `Linked`/`AlreadyLinked` succeed.
6. Otherwise `store.identities.find_or_create_account(preferred_username, sub)`: an existing
   link is `Found`; otherwise the username is derived from `preferred_username`/`sub` and
   claimed atomically in SQL, with `-2`, `-3`, ... suffixes on collisions, creating an
   OIDC-only account (empty password hash). Email is never read.
7. A disabled account → `AccountDisabled`; else `login_session(session, uid)`.

Store: SQL identities and accounts (`lookup_identity`, `claim_oidc_account`, `load_account`,
or `link_identity`), plus the session record. No WS fan-out.

Web: the callback is reached by the browser from the IdP. The app does not fetch it; after
the JSON answer the user returns to the app manually (`AccountDialog.vue` comment) and
`GET /api/me` picks up the new login state.

```mermaid
sequenceDiagram
  autonumber
  participant B as Browser
  participant A as API callback
  participant P as IdP
  participant DB as SQL identities
  participant S as Session store
  B->>A: GET /api/auth/oidc/callback code and state
  A->>S: take oidc_link_for then take pending secrets
  A->>P: token exchange with PKCE
  P-->>A: ID token
  A->>A: verify signature audience nonce
  alt link flow
    A->>DB: link_identity provider sub uid
  else login flow
    A->>DB: find_or_create_account
    A->>S: login_session uid
  end
  A-->>B: 200 AuthUser
```

---

## GET /api/auth/oidc/link

- **Auth**: session (`401 unauthenticated` without a live account); `404 oidc_disabled`.
- **Responses**: `302 Location` to the IdP. Problems: `401 unauthenticated`, `404
  oidc_disabled`, `500 internal_error` (account lookup or session write failed), plus the
  same provider/config codes as login from the authorize step.
- Chain: `crates/api/src/routes/auth/oidc_link.rs:link` → `complete::begin_link`
  (`caller::session_account`; `save_link_for(session, uid)`) → the same `begin_authorize`
  as login, so the pending PKCE secrets are stored and the redirect is identical.
- Store: session record (`oidc_link_for` + the three pending keys).
- Web: `web/app/api/http/auth.ts:startOidcLink` →
  `AccountDialog.vue` "Link OIDC" button (plain navigation).

---

## DELETE /api/auth/oidc/link

- **Auth**: session (`401 unauthenticated`); `404 oidc_disabled`.
- **Rate limit**: none.
- **Request**: provider from `?provider=` or an optional `{"provider": "..."}` body;
  defaults to `"oidc"`.
- **Responses**: `200 {ok:true}`. Problems: `400 last_login_method`, `401 unauthenticated`,
  `404 unknown_provider` (provider not `oidc`), `404 identity_not_linked`, `404
  oidc_disabled`, `500 internal_error`.
- Chain: `crates/api/src/routes/auth/oidc_link.rs:unlink` →
  `crates/auth/src/oidc/complete.rs:unlink`:
  1. provider must be `oidc`;
  2. session account (else `Unauthenticated`);
  3. `store.identities.load_identities(uid)`; no `oidc` member → `NotLinked`;
  4. if the account has no password and no other identity member → `LastLoginMethod`;
  5. `store.identities.unlink_identity(provider, uid)`; `NoLink` → `NotLinked`.
- Store: SQL identity links (read, delete). Session unchanged (the account stays logged in).
- Web: `unlinkOidc` in `web/app/api/http/auth.ts` (generated `oidcUnlink`, sends the provider
  in both query and body) → `useUnlinkOidcMutation` → `AccountDialog.vue` "Unlink OIDC"
  button; then `fetchMe()` so `loginMethods` updates.

```mermaid
sequenceDiagram
  autonumber
  participant D as AccountDialog
  participant A as API unlink
  participant C as auth unlink
  participant DB as SQL identities
  D->>A: DELETE /api/auth/oidc/link provider
  A->>C: unlink store session provider
  C->>DB: load_identities
  alt last login method
    C-->>A: LastLoginMethod
    A-->>D: 400 last_login_method
  else another method remains
    C->>DB: unlink_identity
    A-->>D: 200 ok
  end
```
