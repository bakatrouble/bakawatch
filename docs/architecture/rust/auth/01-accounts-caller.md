# Accounts, account operations and caller resolution

Modules: `crates/auth/src/account/display.rs`, `account.rs`, `caller.rs`.

| Module | Dependencies |
| --- | --- |
| `account/display.rs` | none (pure) |
| `account/mod.rs` | `tower_sessions` (`Session`, `SessionStore`, `Id`), `bakawatch_schema::account::AccountView`, `bakawatch_store::Store`, `bakawatch_telemetry::redact`, `crate::account::display`, `crate::caller`, `crate::local`, `crate::local::hash_async` |
| `caller.rs` | `tower_sessions`, `crate::session::session_user`, `bakawatch_schema::{account::AccountView, room::caller}`, `bakawatch_store::{Store, sql::SqlStoreError}` |

## `account/display.rs` — display-name rules

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `MAX_ACCOUNT_DISPLAY_NAME_LEN` | `pub const usize = 64` | Maximum display-name length in characters. | — |
| `AccountDisplayNameError` | `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum` | `TooLong`, `InvalidCharacters`. | — |
| `validate_account_display_name` | `pub fn validate_account_display_name(raw: Option<&str>) -> Result<Option<String>, AccountDisplayNameError>` | Trims; empty/blank → `None` (clears); over 64 chars → `TooLong`; any control character → `InvalidCharacters`; else `Some(name)`. | None. |
| `presence_name` | `pub fn presence_name<'a>(display_name: Option<&'a str>, username: &'a str) -> &'a str` | Display name when set and non-blank, else the username. Used by the header menu and `presence:batch`. | None. |

## `account.rs` — signed-in account operations

Dependencies: `tower_sessions` (`Session`, `SessionStore`, `Id`),
`bakawatch_schema::account::AccountView`, `bakawatch_store::Store`,
`bakawatch_telemetry::redact::redact`, `accounts`, `caller`,
`local::effective_password_min`, `local::hash_async`.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `ChangeError` | `#[derive(Clone, Debug, PartialEq, Eq)] pub enum` | `Unauthenticated`, `CurrentPasswordRequired`, `InvalidCurrentPassword`, `PasswordTooShort { min }`, `Internal`. | — |
| `DeleteError` | `#[derive(Clone, Debug, PartialEq, Eq)] pub enum` | `Unauthenticated`, `CurrentPasswordRequired`, `InvalidCurrentPassword`, `ConfirmationMismatch`, `OwnedRooms(Vec<String>)`, `Internal`. | — |
| `change_password<T: SessionStore>` | `pub async fn change_password(store: &Store, sessions: &T, session: &Session, current_password: Option<&str>, new_password: &str, password_min_length: u32) -> Result<(), ChangeError>` | Resolves the account, verifies the current password when one is set, enforces `effective_password_min`, hashes the new password off-thread, stores the PHC hash, then revokes every other session of the user and re-tracks the current one. | Argon2id hash (blocking pool); SQL write of the hash; session deletions in the session store + index updates; `tracing::info!` audit line with the hashed uid. Errors: unauthenticated, current password required/wrong, too short, internal (store/hash/session). |
| `verify_current_password` | `async fn verify_current_password(store, account: &AccountView, current_password: Option<&str>) -> Result<(), ChangeError>` (private) | Passwordless accounts pass; otherwise requires the current password and verifies it constant-time. | Reads the hash; argon2 verify off-thread; debug log on mismatch. |
| `revoke_other_sessions<T: SessionStore>` | `async fn revoke_other_sessions(store, sessions, uid: &str, keep: &str) -> Result<(), ChangeError>` (private) | Iterates `live_session_ids(uid)`, deletes every session record except `keep`, then drops each id from the user index (including unparseable index litter). | Session store deletes; index writes. Errors → `Internal`. |
| `delete_account<T: SessionStore>` | `pub async fn delete_account(store: &Store, sessions: &T, session: &Session, current_password: Option<&str>, typed_username: Option<&str>) -> Result<(), DeleteError>` | Resolves the account, refuses while it owns rooms (sorted room list), authorizes the deletion, deletes all sessions, then deletes the account row. | Reads owned rooms; session deletes; deletes the account (row, name key, identities, OIDC links); deletes the current cookie session; `tracing::info!` with the hashed uid. |
| `authorize_delete` | `async fn authorize_delete(store, account, current_password, typed_username) -> Result<(), DeleteError>` (private) | Passwordless account: typed username must equal the username case-insensitively (`trim().to_lowercase()`); otherwise the current password is required and verified. | Reads the hash; argon2 verify. |
| `delete_sessions<T: SessionStore>` | `async fn delete_sessions(store, sessions, uid: &str) -> Result<(), DeleteError>` (private) | Deletes each live session record and forgets it in the index. | Session store + index writes. |
| `DisplayNameError` | `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum` | `Unauthenticated`, `TooLong`, `InvalidCharacters`, `Internal`. | — |
| `set_display_name` | `pub async fn set_display_name(store: &Store, session: &Session, display_name: Option<&str>) -> Result<Option<String>, DisplayNameError>` | Resolves the account, validates the name, stores it (`None` clears). | SQL write; `tracing::info!` audit line. |
| `MeView` | `pub struct` | `user: Option<MeUserView>`, `login_methods: Vec<String>`, `can_create_rooms: bool`, `can_choose_slug: bool`. | — |
| `MeUserView` | `pub struct` | `id`, `username`, `display_name: Option<String>`, `site_role: String`. | — |
| `AccountBackendError` | `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct` | Unit error for a failed account backend; `Display` = "account backend unavailable"; implements `std::error::Error`. | — |
| `me_view` | `pub async fn me_view(store: &Store, session: &Session, allow_anonymous: bool) -> Result<MeView, AccountBackendError>` | Logged-in: loads identities, fills login methods, `can_create_rooms = can_choose_slug = true`. Anonymous: no user, no login methods, `can_create_rooms = allow_anonymous`, `can_choose_slug = false`. | Reads account + identity set. Errors on any store failure. |

## `caller.rs` — session → `Caller`

Purpose: single home for "which account, if any". The anonymous half
(browser-kept `userId` + `userSecret`) is built by the callers themselves.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `site_role_from_str` | `pub fn site_role_from_str(role: &str) -> SiteRole` | `"admin"` → `SiteRole::Admin`, everything else → `User`. | None. |
| `account_caller` | `pub fn account_caller(account: &AccountView) -> Caller` | `Caller::Account { user_id, site_role }`. Room rights still come from room roles. | None. |
| `login_methods` | `pub fn login_methods(account: &AccountView, identities: &[String]) -> Vec<String>` | `"local"` when a password is set, `"oidc"` when the identities set holds `OIDC_IDENTITY_MEMBER`; both when both. | None. |
| `session_account` | `pub async fn session_account(store: &Store, session: &Session) -> Result<Option<AccountView>, SqlStoreError>` | Session uid (no uid → `Ok(None)`), account lookup, `None` when the row is disabled or missing. Store errors propagate so callers fail closed. | One SQL read. |
| `session_caller` | `pub async fn session_caller(store: &Store, session: &Session) -> Result<Option<Caller>, SqlStoreError>` | `session_account` mapped through `account_caller`. | One SQL read. |

A disabled account is treated as anonymous (login refuses it outright with
`403`). `session_account` is the shared resolution used by `/api/me`, the room
REST paths and the WS join path.
