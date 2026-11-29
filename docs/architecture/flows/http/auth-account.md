# Auth and account endpoints

`POST /api/auth/register`, `POST /api/auth/login`, `POST /api/auth/logout`,
`GET /api/auth/policy`, `GET /api/me`, `POST /api/account/password`,
`POST /api/account/display-name`, `DELETE /api/account`.

All eight run inside the session layer. Handlers keep no state beyond
`AuthState { store, config }`, `MeState { store, config }`, and
`PasswordState { store, sessions, config }` (`sessions` is a `ValkeySessionStore`). The
procedures live in `crates/auth`; the API layer only maps outcomes to statuses.

Shared behaviour:

- Password hashing is argon2id with default parameters, run on the blocking pool
  (`crates/auth/src/local/hash_async.rs`). A failed hashing task is an error, never success.
- Login failures are recorded against both the client IP and the lowercased username
  before the handler answers.
- Every handler that needs an account reads it through
  `bakawatch_auth::caller::session_account`, so a disabled account is anonymous.

---

## POST /api/auth/register

Create a local account and log it in.

- **Auth**: anonymous. Refused with `403 local_auth_disabled` when
  `AUTH__LOCAL_AUTH_ENABLED` is false.
- **Rate limit**: none as a layer; the throttle is only read on login.
- **Request**: `Credentials` (`crates/schema/src/http/account.rs`)
  `{username: string, password: string}`. Username: 3–32 chars from `[A-Za-z0-9_.-]`;
  password at least `max(AUTH__PASSWORD_MIN_LENGTH, 8)` characters.
- **Responses**: `201 AuthUser {uid, username, siteRole}` and the session cookie is set.
  Problems: `400 invalid_username`, `400 password_too_short`, `403 local_auth_disabled`,
  `409 username_taken`, `500 internal_error`.

Handler chain:

1. `crates/api/src/routes/auth/mod.rs:register` → `flow::register`.
2. `crates/auth/src/local/flow.rs:register`: refuses when disabled, runs
   `check_registration` (`validate_username` + `effective_password_min`), hashes off-thread.
3. `create_and_login` → `store.accounts.create_account(username, hash)`.
   `AccountsRepo` writes one SQL insert; the unique `username_lower` index decides the
   first claim (`crates/store/src/sql/helpers/accounts.rs:claim_account`), so a case variation of a
   taken name loses with `RegisterOutcome::NameTaken`.
4. `bakawatch_auth::session::login_session` cycles the session id (`session.cycle_id`) and
   stores `uid`; the session store writes `session:{id}` and `SADD user:{uid}:sessions`.
5. Success is logged with the redacted username; the response carries
   `SITE_ROLE_USER` ("user").

Store: SQL account row (insert) + Valkey session record and session index. No room or WS
state, no fan-out.

Web: `web/app/api/http/auth.ts:register` (generated `register` SDK call) →
`web/app/api/mutations.ts:useRegisterMutation` → `web/app/components/auth/RegisterForm.vue`
(submit). The mutation invalidates the `['me']` query key.

```mermaid
sequenceDiagram
  autonumber
  participant R as RegisterForm
  participant A as API register
  participant F as flow register
  participant DB as SQL accounts
  participant S as Session store
  R->>A: POST /api/auth/register
  A->>F: register store session args
  F->>F: validate username and password
  F->>F: argon2id hash off-thread
  F->>DB: create_account
  DB-->>F: Created uid or NameTaken
  F->>S: cycle_id then insert uid
  S-->>F: session record and index
  F-->>A: SignedIn
  A-->>R: 201 AuthUser plus cookie
```

---

## POST /api/auth/login

Username and password login.

- **Auth**: anonymous. `403 local_auth_disabled` when local auth is off.
- **Rate limit**: the store-backed throttle. `throttle::check_login_throttle` reads
  `auth:fail:ip:{ip}` and `auth:fail:user:{lowercased name}` in one script; at or above
  10 IP failures or 5 user failures the answer is `429 too_many_attempts` with
  `Retry-After: <seconds>`. Both counters use a 900 s window, set only on creation.
- **Request**: `Credentials {username, password}`.
- **Responses**: `200 AuthUser` with the session cookie; `401 invalid_credentials` for
  unknown user, wrong password, and an account with no password (one identical body);
  `403 account_disabled`, `403 local_auth_disabled`, `429 too_many_attempts`, `500
  internal_error`.

Handler chain:

1. `crates/api/src/routes/auth/mod.rs:login` reads the socket peer via the never-failing
   `ClientIp` extractor and resolves it through `AuthState::client_ip` (the forwarded client
   behind a trusted proxy). `"unknown"` when it cannot be resolved, then calls `flow::login`.
2. `crates/auth/src/local/flow.rs:login`: `check_throttle`, then `authenticate`.
3. `authenticate`: `store.accounts.find_by_username`; `disabled` → record a failure and
   `AccountDisabled`; `has_password == false` → uniform denial; otherwise
   `store.accounts.password_hash` and `verify_account_password_async`.
4. Every denial calls `record_login_failure` (`store.throttles.record_both`), which bumps
   both counters.
5. Success: `login_session`, then an info log with the redacted username.

Store: SQL account read (and a password-hash read), Valkey throttle counters, Valkey session
record plus index.

Web: `web/app/api/http/auth.ts:login` → `useLoginMutation` →
`web/app/components/auth/LoginForm.vue`. `429` reads the `retry-after` header and appends
"try again in Ns" to the error message.

```mermaid
sequenceDiagram
  autonumber
  participant L as LoginForm
  participant A as API login
  participant T as Throttle
  participant DB as SQL accounts
  participant S as Session store
  L->>A: POST /api/auth/login
  A->>T: check ip and user counters
  alt over quota
    T-->>A: denied retry_after
    A-->>L: 429 too_many_attempts plus Retry-After
  else allowed
    A->>DB: find_by_username
    A->>DB: password_hash
    A->>A: argon2id verify
    alt failure
      A->>T: record_both
      A-->>L: 401 invalid_credentials
    else success
      A->>S: login_session
      A-->>L: 200 AuthUser plus cookie
    end
  end
```

---

## POST /api/auth/logout

- **Auth**: handler level; `403 local_auth_disabled` when local accounts are off.
- **Request**: no body. **Responses**: `200 {ok:true}`; `403 local_auth_disabled`;
  `500 internal_error` when the session cannot be deleted.
- Chain: `crates/api/src/routes/auth/mod.rs:logout` → `flow::logout` →
  `crates/auth/src/session/mod.rs:destroy_session` (`session.delete()`), which is the
  `SESSION_DELETE_SCRIPT` step (delete `session:{id}`, `SREM` from `user:{uid}:sessions`).
- Web: `useLogoutMutation` → `web/app/components/dialogs/AccountDialog.vue` ("Log out").

---

## GET /api/auth/policy

- **Auth**: anonymous. **Rate limit**: none.
- **Response**: `200 AuthPolicy {passwordMinLength}`; `passwordMinLength` is
  `effective_password_min(AUTH__PASSWORD_MIN_LENGTH)`, i.e. never below 8. Always 200.
- Chain: `crates/api/src/routes/auth/mod.rs:policy` (pure).
- Web: `web/app/api/http/auth.ts:getPasswordPolicy` → `useAuthPolicyQuery` (key
  `['auth','policy']`) → `web/app/composables/usePasswordMinLength.ts`, used by the register
  and password forms for client-side validation.

---

## GET /api/me

- **Auth**: none required; a session is used when present. Returns `200` for anonymous
  callers too.
- **Rate limit**: none.
- **Response**: `200 MeResponse {user, loginMethods, canCreateRooms, canChooseSlug}`.
  `user` is `null` for anonymous (including disabled accounts), else
  `{id, username, displayName, siteRole}`. Logged-in callers get
  `canCreateRooms = canChooseSlug = true`; anonymous callers get `canCreateRooms =
  AUTH__ALLOW_ANONYMOUS` and `canChooseSlug = false`. `loginMethods` is `["local"]` when a
  password is set, plus `["oidc"]` when the identities list contains `oidc`.
  Problem: `500 internal_error`.
- Chain: `crates/api/src/routes/account/me.rs:me` → `bakawatch_auth::account::me_view`
  (`crates/auth/src/account/mod.rs`), which reads the session account and, when present,
  `store.identities.load_identities(uid)` (SQL).
- Store: SQL account row and identity links (read only).
- Web: `web/app/api/http/account.ts:getMe` (adapts to the app's `MeResponse`) →
  the session store `web/app/stores/session.ts:fetchMe`, which seeds `['me']`. Consumers: `App.vue`, the
  router guards, header, `AccountDialog`.

---

## POST /api/account/password

Add a password (OIDC-only account) or change it (local account).

- **Auth**: session; `401 unauthenticated` without one; `403 local_auth_disabled` when local
  accounts are off.
- **Rate limit**: none.
- **Request**: `PasswordRequest {currentPassword?: string, newPassword: string}`.
- **Responses**: `204` with no body. Problems: `400 current_password_required`,
  `400 password_too_short`, `401 unauthenticated`, `403 invalid_current_password`,
  `403 local_auth_disabled`, `500 internal_error`.

Handler chain:

1. `crates/api/src/routes/account/mod.rs:change_password` → `account::change_password`.
2. `crates/auth/src/account/mod.rs:change_password`: session account; `verify_current_password`
   (skipped when the account has no password, otherwise reads the hash and verifies argon2id);
   length check against `effective_password_min`; hash off-thread;
   `store.accounts.set_password_hash`.
3. `revoke_other_sessions`: `store.accounts.live_session_ids(uid)` (Valkey index), then for
   every id except the current session `sessions.delete(id)` (record + index) and
   `store.accounts.forget_session`.
4. `track_session(uid, current)` backfills the index if the current session predates it.

Store: SQL account row + hash write; Valkey session records and index (delete others, keep
self). No WS events.

Web: `web/app/api/http/account.ts:changePassword` → `useChangePasswordMutation` →
`web/app/components/auth/PasswordForm.vue` (mounted in `AccountDialog.vue`). The mutation
invalidates `['me']` so `hasPassword`/`loginMethods` refresh.

```mermaid
sequenceDiagram
  autonumber
  participant F as PasswordForm
  participant A as API change_password
  participant C as auth account
  participant DB as SQL accounts
  participant V as Valkey sessions
  F->>A: POST /api/account/password
  A->>C: change_password
  C->>DB: session_account and password_hash
  C->>C: verify current and length
  C->>DB: set_password_hash
  C->>V: live_session_ids
  loop every other session
    C->>V: delete record and forget index
  end
  C->>V: track current session
  A-->>F: 204
```

---

## POST /api/account/display-name

- **Auth**: session; `401 unauthenticated`.
- **Request**: `DisplayNameBody {displayName: string | null}`.
- **Responses**: `200 {displayName}` with the stored value (`null` when cleared).
  Problems: `400 invalid_display_name`, `401 unauthenticated`, `500 internal_error`.
- Chain: `crates/api/src/routes/account/display.rs:set_display_name` →
  `account::set_display_name` → `validate_account_display_name`
  (`crates/auth/src/account/display.rs`: trim, blank clears, max 64 chars, no control characters) →
  `store.accounts.set_display_name` (SQL).
- Side effect on presence: `presence_name(display_name, username)` is what
  `SessionAccounts::resolve` reports for `presence:batch`; a socket's presence name changes
  on its next `room:join`. No HTTP fan-out.
- Web: `setDisplayName` → `useSetDisplayNameMutation` → "Display name" form in
  `web/app/components/dialogs/AccountDialog.vue`; then `fetchMe()`.

---

## DELETE /api/account

- **Auth**: session; `401 unauthenticated`.
- **Request**: optional `DeleteAccountRequest {currentPassword?, typedUsername?}`.
- **Responses**: `200 {ok:true}`. Problems: `400 owned_rooms` (carries `rooms: string[]`,
  sorted), `400 current_password_required`, `401 unauthenticated`, `403
  invalid_current_password`, `403 confirmation_mismatch`, `500 internal_error`.

Handler chain:

1. `crates/api/src/routes/account/delete.rs:delete_account` (optional JSON body defaulting to
   no confirmations) → `account::delete_account`.
2. `crates/auth/src/account/mod.rs:delete_account`: session account;
   `store.rooms.list_owned_rooms(uid)`; a non-empty result returns
   `OwnedRooms(sorted room ids)` before any confirmation check.
3. `authorize_delete`: an account with a password must send the current password; an account
   without one must type its username (case-insensitive, trimmed).
4. `delete_sessions`: every id in `store.accounts.live_session_ids` is deleted from the
   session store and forgotten from the index.
5. `store.accounts.delete_account(uid)` (SQL row plus its links); then `session.delete()`.

Store: SQL rooms (read), SQL account delete, Valkey session records and index. No WS
fan-out: sockets of the deleted user are not closed by this route.

Web: `web/app/api/http/account.ts:deleteAccount` → `useDeleteAccountMutation` →
`AccountDialog.vue` delete dialog (typed username plus current password when the account has
one). `owned_rooms` is surfaced with the room list from the problem body.

```mermaid
sequenceDiagram
  autonumber
  participant D as AccountDialog
  participant A as API delete_account
  participant C as auth account
  participant R as SQL rooms
  participant S as SQL accounts
  participant V as Valkey sessions
  D->>A: DELETE /api/account body confirmations
  A->>C: delete_account
  C->>R: list_owned_rooms
  alt owns rooms
    C-->>A: OwnedRooms
    A-->>D: 400 owned_rooms plus rooms
  else none
    C->>C: verify password or typed name
    C->>V: delete each session and index entry
    C->>S: delete_account
    C->>V: delete current session
    A-->>D: 200 ok
  end
```
