# Sessions, session store, admin, config, test helpers

Modules: `crates/auth/src/session/mod.rs`, `session/store.rs`,
`session/accounts.rs`, `admin/mod.rs`, `admin/create.rs`, `config.rs`,
`test_helpers.rs`.

| Module | Dependencies |
| --- | --- |
| `session/mod.rs` | `tower_sessions` (plus `Arc`/`SessionStore` only for the test helper) |
| `session/store.rs` | `async_trait`, `serde`, `time`, `tower_sessions`, `crate::session::SESSION_TTL_DAYS`, `bakawatch_store::{Store, valkey::{USER_SESSIONS_TTL_SECS, keys}, store::ops scripts}` |
| `session/accounts.rs` | `futures_util::future::BoxFuture`, `tower_sessions`, `bakawatch_schema::room::caller`, `bakawatch_store::Store`, `crate::{accounts::presence_name, caller}` |
| `admin/mod.rs` | `tower_sessions`, `bakawatch_schema::account::AccountView`, `bakawatch_store::{Store, sql::SqlStoreError, cli_admin::now_secs}`, `bakawatch_telemetry::redact`, `crate::{caller::login_methods, session::session_user}` |
| `admin/create.rs` | `crate::local`, `bakawatch_schema::account::AccountView`, `bakawatch_store::{Store, cli_admin}`, `serde_json`, `rpassword` |
| `config.rs` | `serde` |
| `test_helpers.rs` | `axum`, `base64`, `hmac`, `sha2`, `serde_json`, `tokio`, `std::sync::{Arc, Mutex}` |

## `session/mod.rs` — login rules

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `SESSION_USER_KEY` | `pub const &str = "uid"` | Session data key holding the logged-in account uid. | — |
| `SESSION_TTL_DAYS` | `pub const i64 = 30` | Sliding session lifetime in days. | — |
| `test_session` | `pub fn test_session<S: SessionStore>(store: S) -> Session` (`cfg(any(test, feature = "test-helpers"))`) | `Session::new(None, Arc::new(store), None)` for tests. | None. |
| `login_session` | `pub async fn login_session(session: &Session, uid: &str) -> Result<(), session::Error>` | Cycles the session id (so a pre-login id cannot be reused), then inserts `uid`. | Session store write on the response path; error propagates. |
| `session_user` | `pub async fn session_user(session: &Session) -> Option<String>` | The logged-in uid, or `None` for anonymous (a store error also reads as `None`). | Session read. |
| `destroy_session` | `pub async fn destroy_session(session: &Session) -> Result<(), session::Error>` | `session.delete()`: removes the record; the cookie is cleared on the response. | Session store delete. |

## `session/store.rs` — `tower-sessions` adapter over Valkey

No off-the-shelf adapter: the crate uses its own `redis` connection (`Store`)
instead of a second client. Records are JSON; the Valkey key TTL follows the
record's `expiry_date`, giving a sliding ~30-day expiry.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `backend_error` | `fn backend_error<E: Display>(err: E) -> session_store::Error` (private) | Wraps any error as `Error::Backend(string)`. | None. |
| `session_key` | `pub fn session_key(id: &Id) -> String` | Valkey key of one session record (`bakawatch_store::valkey::keys::session_record`). | None. |
| `SessionUid` | `#[derive(Debug, Deserialize, Default)] struct` (private) | Typed view `{uid: Option<String>}` with a lenient deserializer. | — |
| `deserialize_optional_uid_lenient` | `fn deserialize_optional_uid_lenient<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>` (private) | JSON string → `Some`, everything else → `None`, never an error. | None. |
| `record_uid` | `pub fn record_uid(record: &Record) -> Option<&str>` | The `uid` inside a record's data when it is a string; a non-string degrades to anonymous. | None. |
| `record_ttl_secs` | `pub fn record_ttl_secs(record: &Record) -> u64` | Remaining lifetime, clamped to `[1, (SESSION_TTL_DAYS+1)*24*3600]` so clock skew cannot create an immortal key. | None. |
| `ValkeySessionStore` | `#[derive(Debug, Clone)] pub struct` | Wraps `Store`. | — |
| `ValkeySessionStore::new` | `pub fn new(store: Store) -> Self` | Constructor. | None. |
| `ValkeySessionStore::store` | `pub fn store(&self) -> &Store` | Underlying store (tests, live-Valkey probe). | None. |
| `impl SessionStore for ValkeySessionStore::create` | `async fn create(&self, record: &mut Record) -> session_store::Result<()>` | Serializes the record and claims the id with `SETEX`-only-when-absent in one Lua step, also `SADD`ing the id into `user:{uid}:sessions` and refreshing that index TTL. On a collision assigns a fresh `Id` and retries, up to 8 times, then errors. | Valkey script; debug log. |
| `…::save` | `async fn save(&self, record: &Record) -> session_store::Result<()>` | Serializes and overwrites the record, with the same conditional index `SADD` + `EXPIRE` in one step. | Valkey script. |
| `…::load` | `async fn load(&self, session_id: &Id) -> session_store::Result<Option<Record>>` | Reads the JSON; missing → `None`; expired (`expiry_date <= now`) → deletes the key, debug log, `None`. | Valkey read (and delete on expiry). |
| `…::delete` | `async fn delete(&self, session_id: &Id) -> session_store::Result<()>` | One step: `GET`, `DEL`, parse the uid out of the JSON, `SREM` the id from the user index. A missing record resolves fine. | Valkey script; debug log. |

## `session/accounts.rs` — resolver used by the WS join path

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `AccountSession` | `#[derive(Clone, Debug)] pub struct` | `caller: Caller`, `presence_name: String` (display name, else username). | — |
| `AccountResolver` | `pub trait: Debug + Send + Sync` | `fn resolve<'a>(&'a self, session: &'a Session) -> BoxFuture<'a, Option<AccountSession>>`. The socket only asks. | — |
| `SessionAccounts` | `#[derive(Clone, Debug)] pub struct` | Resolver over the SQL account rows. | — |
| `SessionAccounts::new` | `pub fn new(store: Store) -> Self` | Constructor. | None. |
| `impl AccountResolver for SessionAccounts` | `fn resolve<'a>(...) -> BoxFuture<'a, Option<AccountSession>>` | `session_account` (store errors → `None`), then caller + presence name. | One SQL read per `room:join`. |

## `admin/mod.rs` — admin account management

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `AccessError` | `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum` | `Unauthenticated`, `Forbidden`, `Internal`. | — |
| `UserView` | `pub struct` | `id`, `username`, `site_role`, `disabled`, `login_methods`, `created_at` (as stored). | — |
| `UserChange` | `#[derive(Clone, Debug, Default, PartialEq, Eq)] pub struct` | `site_role: Option<String>`, `disabled: Option<bool>`; absent = unchanged. | — |
| `UpdateError` | `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum` | `InvalidSiteRole`, `NotFound`, `SelfAction`, `Internal`. | — |
| `admin_session_account` | `async fn admin_session_account(store, session) -> Result<Option<AccountView>, SqlStoreError>` (private) | Session uid via the admin repo, `None` for anonymous or disabled. | SQL read. |
| `admin_actor` | `pub async fn admin_actor(store: &Store, session: &Session) -> Result<String, AccessError>` | `None` → `Unauthenticated`; role `"admin"` → uid; else `Forbidden`; store error → `Internal`. | SQL read. |
| `list_users` | `pub async fn list_users(store: &Store, limit: u64, offset: u64) -> Result<Vec<UserView>, UpdateError>` | Loads all accounts (store order), slices with saturating arithmetic (offset clamped to the length), converts each row (identities per row). | SQL reads; `Internal` on failure. |
| `update_user` | `pub async fn update_user(store: &Store, actor: &str, uid: &str, change: &UserChange) -> Result<UserView, UpdateError>` | Validates the role, loads the target, refuses a self-disable/self-demote, applies the role then the disabled flag, reloads and returns the view. | Role/disabled writes, one audit entry per applied change, session revocation on disable, audit log lines with hashed ids. |
| `validate_role_change` | `fn validate_role_change(&UserChange) -> Result<(), UpdateError>` (private) | Only `None`, `"user"`, `"admin"`. | None. |
| `is_self_action` | `fn is_self_action(actor, target, change) -> bool` (private) | True for self with `site_role == "user"` or `disabled == true`. | None. |
| `load_account` | `async fn load_account(store, uid) -> Result<AccountView, UpdateError>` (private) | `NotFound` when missing. | SQL read. |
| `reload_account` | `async fn reload_account(store, target) -> Result<AccountView, UpdateError>` (private) | Re-reads; a vanished row returns the previous clone. | SQL read. |
| `apply_site_role` | `async fn apply_site_role(store, actor, target, role) -> Result<(), UpdateError>` (private) | No-op when unchanged; else writes the role, appends `admin.set_role`, logs. | SQL write + audit entry. |
| `apply_disabled` | `async fn apply_disabled(store, actor, target, disabled) -> Result<(), UpdateError>` (private) | No-op when unchanged; writes the flag, appends `admin.disable`/`admin.enable`, and on disable revokes every session. | SQL write, audit entry, session revocation, log line. |
| `user_view` | `async fn user_view(store, account) -> Result<UserView, UpdateError>` (private) | Loads identities and builds the view. | SQL read. |
| `append` | `async fn append(store, actor, action, target) -> Result<(), UpdateError>` (private) | Appends one `audit:admin` entry. | Audit write. |
| `audit_entry` | `pub fn audit_entry(actor: &str, action: AuditAction, target: &str) -> AuditEntry` | The entry `{actor, action, target, time_secs}` with `time_secs = now_secs()`. | None. |
| `revoke_all_sessions` | `pub async fn revoke_all_sessions(store: &Store, uid: &str) -> Result<(), UpdateError>` | One store step (`revoke_sessions_fast`) deleting records and index entries; logs the revoked count. | Session deletion. |
| `session_uid` | `pub async fn session_uid(session: &Session) -> Option<String>` | `session_user` re-export for callers that need the id only. | Session read. |

## `admin/create.rs` — `admin create` decision logic

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `AUDIT_ACTOR_CLI` | `pub const &str = "cli"` | Actor recorded in CLI audit entries. | — |
| `AUDIT_ACTION_CREATE` | `pub const &str = "admin.create"` | Audit action for a new account. | — |
| `AUDIT_ACTION_PROMOTE` | `pub const &str = "admin.promote"` | Audit action for promoting an existing account. | — |
| `PasswordReader` | `pub trait` | `fn read_password(&self) -> Result<String, AdminError>`. Implementations: `TerminalTwicePrompt`, the binary's `StdinLine` (`src/cli/admin/create.rs`), canned test values. | — |
| `AdminOutcome` | `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum` | `Promoted`, `Created`. | — |
| `AdminError` | `#[derive(Debug, Clone, PartialEq, Eq)] pub enum` | `Usage(String)` (exit 2), `Store(String)` (exit 1). | — |
| `AdminError::exit_code` | `pub fn exit_code(&self) -> i32` | `Usage` → 2, `Store` → 1. | None. |
| `AdminError::message` | `pub fn message(&self) -> &str` | One-line message; never contains the password. | None. |
| `audit_entry` | `pub fn audit_entry(action: AuditAction, target: &str, now_secs: u64) -> AuditEntry` | The entry with `actor: "cli"`, `time_secs` from `now_secs`. | None. |
| `now_secs` | `pub fn now_secs() -> u64` | Unix seconds from the store helper. | None. |
| `ensure_admin<P: PasswordReader>` | `pub async fn ensure_admin(store: &Store, reader: &P, username: &str, password_min_length: u32) -> Result<AdminOutcome, AdminError>` | Validates the username; an existing account is promoted (password untouched); otherwise reads the password, enforces the effective minimum, hashes with argon2id and creates an admin. A lost concurrent claim promotes the winner. Each path appends one audit entry. | SQL writes, audit entries, terminal/stdin read, argon2 hash. Usage errors before any store work only for the username. |
| `TerminalTwicePrompt` | `pub struct` | Double no-echo prompt via `rpassword`. | Reads the terminal; mismatch → `Usage("passwords do not match")`; prompt failure → `Store`. |
| `read_password_stdin` | `pub fn read_password_stdin() -> Result<String, AdminError>` | One line from stdin, trailing `\n`/`\r` stripped, no second prompt (automation). | Reads stdin; read failure → `Store`. |
| `lookup` | `async fn lookup(store, username) -> Result<Option<AccountView>, AdminError>` (private) | `admin.find_by_name`. | SQL read; error message includes the store error debug. |
| `append_audit` | `async fn append_audit(store, action, username) -> Result<(), AdminError>` (private) | Writes one `audit:admin` entry. | Audit write. |

## `config.rs` — `AuthArgs`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `AuthArgs` | `#[derive(Debug, Clone, Deserialize)] #[serde(default)] pub struct` | `password_min_length: u32` (default 12; root validation enforces ≥ 8), `local_auth_enabled: bool` (default true), `allow_anonymous: bool` (default true), `oidc_issuer`, `oidc_client_id`, `oidc_client_secret`, `oidc_redirect_url` (all `Option<String>`, default `None`). | — |
| `impl Default for AuthArgs` | `fn default() -> Self` | The values above. | None. |
| `AuthArgs::oidc_enabled` | `pub fn oidc_enabled(&self) -> bool` | True only when all four OIDC values are set and non-blank. A partial set is not a startup error; OIDC simply stays off. | None. |

Environment names are the `[auth]` keys under `AUTH__` (`AUTH__OIDC_ISSUER`,
`AUTH__ALLOW_ANONYMOUS`, ...); the root loader merges the layers.

## `test_helpers.rs` — fake OIDC provider (feature `test-helpers`)

Never compiled into release builds (`axum`, `base64`, `hmac`, `sha2` are
optional deps enabled by the feature).

| Item | Signature | Purpose |
| --- | --- | --- |
| `CLIENT_ID` | `pub const &str = "test-client"` | Client id the fake accepts. |
| `CLIENT_SECRET` | `pub const &str = "test-secret"` | Secret the HS256 tokens are signed with. |
| `FakeIdp` | `#[derive(Debug, Clone, Default)] pub struct` | `inner: Arc<Mutex<FakeIdpInner>>`. |
| `FakeIdpInner` | `#[derive(Debug, Default)] pub struct` | `issuer`, `sub`, `preferred_username`, `nonce`. |
| `discovery` | `async fn discovery(AxumState(idp)) -> AxumJson<Value>` | `GET /.well-known/openid-configuration` with authorize/token/userinfo/jwks endpoints and HS256. |
| `jwks` | `async fn jwks() -> AxumJson<Value>` | Empty key set (HS256 verifies with the client secret). |
| `token` | `async fn token(AxumState(idp)) -> AxumJson<Value>` | Mints an HS256 ID token with `iss`, `aud`, `sub`, `iat`, `exp`, optional `nonce` and `preferred_username`, plus a fake access token. |
| `hs256_jwt` | `pub fn hs256_jwt(secret: &str, claims: &Value) -> String` | Base64url header/payload + HMAC-SHA256 signature. |
| `spawn_idp` | `pub async fn spawn_idp(idp: FakeIdp) -> String` | Binds `127.0.0.1:0`, records the issuer, spawns an axum server, returns the base URL. |

## Session lifecycle sequence

```mermaid
sequenceDiagram
    participant C as client
    participant L as "tower-sessions layer"
    participant H as handler
    participant A as "auth::session"
    participant V as "ValkeySessionStore"
    participant K as "Valkey"
    C->>L: request + Cookie bakawatch_session
    L->>V: load(id)
    V->>K: GET session:{id}
    K-->>V: JSON record
    V->>V: expiry check (delete key when expired)
    V-->>L: record or none
    L->>H: request with Session
    H->>A: session_user() -> uid
    A-->>H: uid or none
    H-->>L: response
    L->>V: save(record) when changed
    V->>K: SETEX + SADD user:{uid}:sessions
    L-->>C: Set-Cookie (id cycled on login)
```

On login `login_session` cycles the id before inserting `uid`; on logout
`destroy_session` deletes the record, and the layer clears the cookie.

## Password change sequence

```mermaid
sequenceDiagram
    participant C as client
    participant H as "api::account_routes"
    participant A as "auth::account"
    participant BP as "spawn_blocking (argon2)"
    participant DB as Store
    participant V as "ValkeySessionStore"
    C->>H: POST /api/account/password {currentPassword?, newPassword}
    H->>A: change_password(store, sessions, session, ...)
    A->>DB: session_account -> AccountView
    alt account has a password
        A->>DB: password_hash(uid)
        A->>BP: verify_account_password_async(current, hash)
        BP-->>A: true / false
    end
    A->>A: effective_password_min check
    A->>BP: hash_account_password_async(new)
    BP-->>A: PHC hash
    A->>DB: set_password_hash(uid, hash)
    A->>DB: live_session_ids(uid)
    loop every session except the current
        A->>V: delete(id)
        A->>DB: forget_session(uid, id)
    end
    A->>DB: track_session(uid, current id)
    A-->>H: Ok
    H-->>C: 204
```

Errors: `CurrentPasswordRequired` (has a password, none sent → 400),
`InvalidCurrentPassword` (403), `PasswordTooShort` (400),
`Unauthenticated` (401), `Internal` (500). An OIDC-only account (empty hash)
adds a password without the current one.
