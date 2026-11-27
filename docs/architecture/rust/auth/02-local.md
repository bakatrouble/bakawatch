# Local accounts: password rules, register/login, throttle

Modules: `crates/auth/src/local/mod.rs`, `local/flow.rs`,
`local/hash_async.rs`, `throttle.rs`.

| Module | Dependencies |
| --- | --- |
| `local/mod.rs` | `argon2`, `thiserror`, `bakawatch_store::identities::{USERNAME_MAX_LEN, USERNAME_MIN_LEN}` |
| `local/flow.rs` | `tower_sessions`, `bakawatch_schema::account::AccountView`, `bakawatch_store::{Store, accounts}`, `bakawatch_telemetry::redact`, `crate::local`, `crate::session`, `crate::throttle` |
| `local/hash_async.rs` | `thiserror`, `tokio::task`, `crate::local` |
| `throttle.rs` | `bakawatch_store::{Store, repos::throttles::LOGIN_* constants, valkey::{StoreError, keys::login_throttle_keys}}` |

## `local/mod.rs` — credential rules and argon2id

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `PASSWORD_MIN_LEN_FLOOR` | `pub const u32 = 8` | Floor applied to the configured minimum; never lowered. | — |
| `UsernameError` | `#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)] pub enum` | `TooShort` (< 3), `TooLong` (> 32), `InvalidChars`. `Display` messages are fixed strings. | — |
| `validate_username` | `pub fn validate_username(name: &str) -> Result<(), UsernameError>` | 3–32 characters, only `[a-zA-Z0-9_.-]`. Uniqueness (case-insensitive) is enforced at claim time, not here. | None. |
| `effective_password_min` | `pub fn effective_password_min(configured: u32) -> u32` | `configured.max(8)`. | None. |
| `hash_password` | `pub fn hash_password(password: &str) -> Result<String, argon2::password_hash::Error>` | Argon2id with default parameters and a fresh random salt; returns the PHC string (`$argon2id$...`). | Allocates; fails only on a password over argon2's length cap or allocator exhaustion. |
| `verify_password` | `pub fn verify_password(password: &str, hash: &str) -> bool` | Parses the PHC hash and runs the crate's constant-time verify. `false` for a wrong password and for a malformed hash. | None. |

The same primitive and parameters are used for anonymous room secrets
(`bakawatch-realtime::identity` per the module doc).

## `local/flow.rs` — register, login, logout

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `SignedIn` | `pub struct` | `uid`, `username`, `site_role`. | — |
| `RegisterRefusal` | `pub enum` | `Disabled`, `InvalidUsername(String)`, `PasswordTooShort { min }`, `NameTaken`, `Internal`. | — |
| `LoginRefusal` | `#[derive(Clone, Copy, ...)] pub enum` | `Disabled`, `Throttled { retry_after_secs }`, `InvalidCredentials`, `AccountDisabled`, `Internal`. | — |
| `register` | `pub async fn register(store, session, enabled: bool, password_min_length: u32, username: &str, password: &str) -> Result<SignedIn, RegisterRefusal>` | Disabled check, username/password policy, hash, then `create_and_login`. | Argon2 hash off-thread; atomic account claim; session login; `tracing::info!(outcome="created")`. Errors map to the refusals. |
| `check_registration` | `fn check_registration(username, password, password_min_length) -> Result<(), RegisterRefusal>` (private) | Validates the username, then the effective password minimum, before any store work. | None. |
| `create_and_login` | `async fn create_and_login(store, session, username, hash) -> Result<SignedIn, RegisterRefusal>` (private) | Creates the row, logs the session in, logs the audit line, returns `site_role = "user"`. | SQL write; session cycle + insert. |
| `create_account_row` | `async fn create_account_row(store, username, hash) -> Result<String, RegisterRefusal>` (private) | `accounts.create_account`; `Created {uid}` or `NameTaken` (debug log). | Atomic claim of `username_lower` in the SQL `accounts` table. |
| `login` | `pub async fn login(store, session, enabled, client_ip: &str, username: &str, password: &str) -> Result<SignedIn, LoginRefusal>` | Disabled check → throttle → `authenticate` → session login → audit line. | Throttle reads; argon2 verify off-thread; failure counters written; session cycle + insert. |
| `check_throttle` | `async fn check_throttle(store, client_ip, username) -> Result<(), LoginRefusal>` (private) | Runs `throttle::check_login_throttle`; a store error denies (`Internal`), a denial becomes `Throttled` with the wait. | One store round trip; debug log on throttle. |
| `authenticate` | `async fn authenticate(store, client_ip, username, password) -> Result<AccountView, LoginRefusal>` (private) | Looks up by username; unknown → uniform invalid (failure recorded); disabled → failure recorded + `AccountDisabled`; no password set → uniform invalid; else `CredentialCheck::verify`. | SQL read, counter writes. |
| `CredentialCheck` | `struct { store, client_ip, username }` (private) | One password attempt context. | — |
| `CredentialCheck::reject_invalid` | `async fn reject_invalid(&self) -> LoginRefusal` (private) | Records the failure and returns `InvalidCredentials` (debug log). | Counter write. |
| `CredentialCheck::verify` | `async fn verify(&self, account: &AccountView, password: &str) -> Result<(), LoginRefusal>` (private) | Reads the hash (missing → invalid), verifies off-thread; wrong → invalid; task failure → `Internal` (fail closed). | Hash read, argon2 verify. |
| `logout` | `pub async fn logout(session: &Session) -> Result<(), tower_sessions::session::Error>` | Deletes the session record. | Session delete; `tracing::info!("auth logout")`. |
| `record_failure` | `async fn record_failure(store, ip, username)` (private) | Best-effort `record_login_failure`; the error is ignored. | Counter write. |

```mermaid
sequenceDiagram
    participant C as client
    participant H as "api::auth::login"
    participant F as "flow::login"
    participant T as "throttle"
    participant DB as Store
    participant BP as "spawn_blocking (argon2)"
    participant S as "session store"
    C->>H: POST /api/auth/login {username,password}
    H->>F: login(store, session, ip, ...)
    F->>T: check_login_throttle(ip, username)
    T->>DB: check_both(ip key, user key)
    DB-->>T: fails + TTLs
    T-->>F: allowed / retry_after
    alt denied
        F-->>H: Throttled{retry_after_secs}
        H-->>C: 429 + Retry-After
    else allowed
        F->>DB: find_by_username
        DB-->>F: account or none
        F->>BP: verify_account_password_async
        BP-->>F: true / false
        alt failure
            F->>DB: record_both(ip, user)
            F-->>H: InvalidCredentials
            H-->>C: 401 invalid_credentials
        else success
            F->>S: cycle_id + insert "uid"
            F-->>H: SignedIn
            H-->>C: 200 AuthUser + Set-Cookie
        end
    end
```

## `local/hash_async.rs` — off-thread hashing

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `AccountArgonError` | `#[derive(Debug, Error, PartialEq, Eq)] pub enum` | `Hash(String)` (argon2 step failed), `Blocking(String)` (task panicked/cancelled). | — |
| `blocking_failed` | `fn blocking_failed(&JoinError) -> String` (private) | Message with no secret and no hash. | None. |
| `account_join_error` | `fn account_join_error(&JoinError) -> AccountArgonError` (private) | Maps a join failure to `Blocking`. | None. |
| `blocking` | `async fn blocking<F,T>(f: F) -> Result<T, JoinError>` (private) | `tokio::task::spawn_blocking`. | Blocking-pool task. |
| `hash_account_password_async` | `pub async fn hash_account_password_async(password: &str) -> Result<String, AccountArgonError>` | Owns the password, hashes on the blocking pool. | Blocking-pool task; `Err` only on hash or task failure. |
| `verify_account_password_async` | `pub async fn verify_account_password_async(password: &str, hash: &str) -> Result<bool, AccountArgonError>` | Owns both strings, verifies on the blocking pool. `Ok(false)` for a wrong password or malformed hash; `Err` only when the task fails, never `Ok(true)` on failure. | Blocking-pool task. |

## `throttle.rs` — store-backed login throttle

Policy constants (`LOGIN_FAIL_WINDOW_SECS`, `LOGIN_MAX_FAILS_PER_IP`,
`LOGIN_MAX_FAILS_PER_USER`) come from `bakawatch_store::repos::throttles`; the
key builder `login_throttle_keys` is a Valkey key builder
(`bakawatch_store::valkey::keys`). Counters are `auth:fail:ip:{ip}` and
`auth:fail:user:{name}`, fixed window set only at creation, so failures never
extend it.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `ThrottleDecision` | `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct` | `allowed: bool`, `retry_after_secs: u64` (zero when allowed). | — |
| `evaluate_login_throttle` | `pub fn evaluate_login_throttle(ip_fails: u64, user_fails: u64, ip_ttl_secs: Option<i64>, user_ttl_secs: Option<i64>) -> ThrottleDecision` | Both counters below their caps → allowed. Otherwise `retry_after` = the longest positive TTL, else `LOGIN_FAIL_WINDOW_SECS`, at least 1. | None. |
| `check_login_throttle` | `pub async fn check_login_throttle(store: &Store, client_ip: &str, username: &str) -> Result<ThrottleDecision, StoreError>` | Builds both keys, one store round trip returning both counters and TTLs, then evaluates. | One Valkey round trip. `Err` means "deny" for the caller. |
| `record_login_failure` | `pub async fn record_login_failure(store: &Store, client_ip: &str, username: &str) -> Result<(u64, u64), StoreError>` | Increments both counters in one round trip, setting the window only on creation. | One Valkey round trip. |

The throttle is a plain function called by the handler, not a governor layer: a
request body (the username) is awkward to key a layer on.
