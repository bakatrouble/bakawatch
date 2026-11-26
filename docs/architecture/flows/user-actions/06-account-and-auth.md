# User actions: account and authentication

Scope: register, log in (local and OIDC), log out, link/unlink an OIDC
identity, add/change a password, set an account display name, and delete the
account.

UI entry points: `web/src/components/account/AccountControls.vue` (header and
room header), `web/src/components/auth/AuthModal.vue` (`LoginForm.vue`,
`RegisterForm.vue`), `web/src/components/dialogs/AccountDialog.vue`
(`PasswordForm.vue`), and the route `/account`. The login and register forms are
only reachable through the modal (header buttons, or a guarded route).

Two session facts that shape every action:

- The session is an HttpOnly cookie (`bakawatch_session`) backed by the
  Valkey session store; the browser never sees a token. `GET /api/me` is the
  only session read, and `useSessionStore` caches its answer.
- A room socket's identity is fixed at `room:join` time
  (`socket.user_id`, `socket.role`, `socket.caller`). Logging in or out in the
  same tab does **not** change an already-joined socket; it takes effect on
  the next `room:join` (reload, reconnect, or rejoin).

---

## 1. Register a local account

**Where it starts.** `AccountControls` `Register` button →
`authModal.openRegister()` → `AuthModal` → `RegisterForm`.

**Preconditions.** `LOCAL_AUTH_ENABLED` (otherwise `403 local_auth_disabled`).
Client-side valibot rules: username 3–32 chars `[A-Za-z0-9_.-]`; password at
least the server minimum (`usePasswordMinLength`, loaded from
`GET /api/auth/policy`, floor 8).

**Frontend chain.** submit → `RegisterForm.onSubmit` → valibot →
`useRegisterMutation` (`web/src/api/mutations.ts`) →
`web/src/api/http/auth.ts:register` → `POST /api/auth/register
{username, password}` → on success `fetchMe()` (refresh the session) and
`emit('success')`; the modal closes, the page stays.

**Backend chain.** `crates/api/src/routes/auth.rs:register` →
`crates/auth/src/local/flow.rs:register`: refuse when disabled; validate the
username and password length; hash off-thread; `accounts.create_account`
(atomic, case-insensitive name claim); `login_session` writes the session
cookie; answer `201 AuthUser {uid, username, siteRole}`.

**Store writes.** The SQL `accounts` row (with its `username_lower` unique
claim) and the session record.

**Resulting UI.** Header switches to the account dropdown (`displayName` or
`username`); `canCreateRooms`/`canChooseSlug` from the refreshed `/api/me`
enable custom-slug creation. Pending room settings/playlist forms now send the
session cookie instead of the anonymous pair.

**Errors.** `409 username_taken` → `That username is already taken.`;
`400 invalid_username` / `password_too_short` with the server message;
`403 local_auth_disabled`; `500` backend unavailable. All inline in the form.

---

## 2. Log in (local)

**Where it starts.** `AccountControls` `Log in` (`authModal.openLogin()`), or a
guarded route (`/account`, `/admin`) sent to `/` with the modal open, which
remembers the page (`LoginForm.vue`).

**Frontend chain.** submit → valibot (username ≥3, password non-empty) →
`useLoginMutation` → `web/src/api/http/auth.ts:login` →
`POST /api/auth/login {username, password}` → success → `fetchMe()` →
`emit('success')` (modal closes; when a guarded route opened the
modal, the modal pushes that route, see `auth-modal.ts:takeAfterLogin`).

**Backend chain.** `crates/api/src/routes/auth.rs:login` →
`crates/auth/src/local/flow.rs:login`: throttle check first (per client IP and
username; client IP resolved through the trusted-proxy policy, `"unknown"` when absent); look up and
verify (uniform failure); disabled account → `403`; `login_session`.
`429` carries `Retry-After`.

**Resulting UI.** Same as register. A room socket already open stays as it
was until the next join; a room rejoin after login carries the account
identity and the account display name (the server fills `username` from the
presence name when the client sends none).

**Errors.** `401 invalid_credentials` → `Wrong username or password.`
(identical for unknown user); `403 account_disabled` / `local_auth_disabled`;
`429 too_many_attempts` → `Too many login attempts, try again in Ns.`

---

## 3. Log in with OIDC

**Where it starts.** `Continue with OIDC` in `LoginForm` / `RegisterForm` →
`api.auth.startOidcLogin` (`web/src/api/http/auth.ts`), which does a plain
navigation (not fetch): `window.location.assign('/api/auth/oidc/login')`.

**Backend chain.** `crates/api/src/routes/oidc_routes.rs:login` (404 when OIDC
is disabled) → `begin_authorize` → `bakawatch_auth::oidc::complete::begin_login`:
discovery from `OIDC_ISSUER`, PKCE S256 authorize URL with fresh `state` and
`nonce`, pending login stored in the session, `302` to the IdP.

The IdP redirects back to `GET /api/auth/oidc/callback?code&state` →
`complete_callback`: validate `state`, exchange the code, verify the ID token
(signature + nonce), then find the account by
`user:identity:{provider}:{sub}` or create one; `login_session`; answer `200
AuthUser` as **JSON**.

**Resulting UI.** The browser ends on a JSON document, not the app. The user
returns to the app manually (browser back or the site URL); the session cookie
is already set, so the header shows the account. This is the documented
behaviour of the callback (the frontend comment in `AccountDialog.vue` says
the same). Linking has the same shape (action 5).

**Errors.** `400 invalid_state` / missing params, `401 oidc_provider_error` /
`session_changed`, `403 account_disabled`, `404 oidc_disabled`, `409
identity_already_linked`, `502` IdP/transport failure. These render as raw
problem JSON on the callback page.

---

## 4. Log out

**Where it starts.** `AccountControls` account dropdown → `Log out`
(`onLogout`), or `AccountDialog` → `Log out`.

**Frontend chain.** `useLogoutMutation` → `web/src/api/http/auth.ts:logout` →
`POST /api/auth/logout` → `fetchMe()` (now anonymous) →
`router.push('/')` (the dialog also closes).

**Backend chain.** `crates/api/src/routes/auth.rs:logout` (403 when local auth
is disabled) → `crates/auth/src/local/flow.rs:logout` → `destroy_session`;
answer `200 {ok:true}`.

**Resulting UI.** Header returns to `Log in` / `Register` / `Preferences`.
`/admin` and `/account` guards send a logged-out visitor to `/` with the login
modal open, and a logged-in non-admin to `/`. An open room socket is
unchanged; after a reload it joins anonymously and lists the same room only
if anonymous joining is allowed or the account still owns it (the room owner
id is the account uid, so an anonymous rejoin is no longer the owner).

**Errors.** `403 local_auth_disabled`, `500`.

---

## 5. Link or unlink an OIDC identity

**Where it starts.** `AccountDialog` → `Link OIDC` / `Unlink OIDC`.

**Link.** `api.auth.startOidcLink()` → `GET /api/auth/oidc/link`
(`crates/api/src/routes/oidc_link.rs:link`). Requires a session; when OIDC is
disabled → `404 oidc_disabled`. `begin_link` records the current uid as the
link target, then the same authorize redirect as login. The callback branches
on that target: it attaches the identity to the account
(`CallbackSuccess::Linked`) instead of signing in, and answers `200 AuthUser`
JSON (same manual-return shape as action 3).

**Unlink.** `useUnlinkOidcMutation` → `web/src/api/http/auth.ts:unlinkOidc` →
`DELETE /api/auth/oidc/link?provider=<p>` (a JSON body `{provider}` is also
accepted; default `oidc`). Provider = the first `/api/me` login method that is
not `local`, else `oidc`. Then `fetchMe()`.

**Backend chain (unlink).** `oidc_link.rs:unlink` → `oidc::complete::unlink`:
requires a session (`401`), provider must be known (`404 unknown_provider`),
identity must be linked (`404 identity_not_linked`), and unlinking the **last**
login method is refused (`400 last_login_method`, "add a password before
unlinking"). Success removes the identity row and its `user:{uid}:oidc` index
member; answer `200 {ok:true}`.

**Resulting UI.** The dialog's `Login methods` line and the password form's
"add" vs "change" mode follow the refreshed `/api/me`. Unlinking the last
method leaves a toast/inline error instead of succeeding.

**Errors.** `400 last_login_method`, `401 unauthenticated`,
`404 identity_not_linked` / `unknown_provider` / `oidc_disabled`.

---

## 6. Add or change the account password

**Where it starts.** `AccountDialog` → `PasswordForm` (shown when the account
has a password, or when it has no `local` login method so adding one is
allowed). Fields: current password (only when one exists), new password,
confirm; all three validated client-side, confirm must match.

**Frontend chain.** submit → `useChangePasswordMutation` →
`web/src/api/http/account.ts:changePassword` →
`POST /api/account/password {currentPassword?, newPassword}` → success clears
the fields and shows `Password changed.` / `Password added.`, then `fetchMe`.

**Backend chain.** `crates/api/src/routes/account_routes.rs:change_password`
(403 when local auth is disabled) → `crates/auth/src/account.rs:
change_password`: session required (`401`); when the account already has a
password the current one must verify (`400 current_password_required`, `403
invalid_current_password`); new password ≥ effective minimum; store the new
argon2id hash; revoke every **other** session of the user (keeping the
current one) and keep the session index consistent.

**Store writes.** `user:{uid}` password hash; session records of other
sessions deleted; `user:{uid}:sessions` index updated.

**Resulting UI.** The current tab stays logged in; other browsers are logged
out. The dialog's labels switch from "Add password" to "Change password".

**Errors.** `401`, `400 current_password_required` / `password_too_short`,
`403 invalid_current_password` / `local_auth_disabled`, `500`.

---

## 7. Set or clear the account display name

**Where it starts.** `AccountDialog` → `Display name` input
(`aria-label`/label "Display name", max 64) → `Save`.

**Frontend chain.** `useSetDisplayNameMutation` →
`web/src/api/http/account.ts:setDisplayName(displayName | null)` →
`POST /api/account/display-name {displayName}` → the dialog stores the
returned value, shows `Display name saved.` / `Display name cleared.`, then
`fetchMe`.

**Backend chain.** `crates/api/src/routes/account_display.rs` →
`crates/auth/src/account.rs:set_display_name`: session required; trimmed; at
most 64 chars and no control characters (`invalid_display_name`); `null`
clears. The username stays fixed.

**Resulting UI.** Header label, `AccountControls.accountLabel`, and the
`username` sent on the next `room:join` (the server fills it from the
presence name) change. The room display name is a different setting
(`05-settings-and-moderation.md` §1).

---

## 8. Delete the account

**Where it starts.** `AccountDialog` → `Delete account` → a second modal:
type the username, and the current password when the account has one, then
`Delete account`.

**Preconditions.** The client requires the typed name to match the username
case-insensitively before sending. The server refuses while the account still
owns rooms.

**Frontend chain.** `useDeleteAccountMutation` →
`web/src/api/http/account.ts:deleteAccount({currentPassword?, typedUsername})`
→ `DELETE /api/account`. On success: close the dialogs, `fetchMe()`,
`router.push('/')`. On `owned-rooms`: the error carries the room ids, which
the dialog lists (`Owned rooms: a, b. Delete or transfer them first.`) and
keeps the confirmation open.

**Backend chain.** `crates/api/src/routes/account_delete.rs:delete_account` →
`crates/auth/src/account.rs:delete_account`:

1. resolve the account (`401` when anonymous);
2. `rooms.list_owned_rooms(uid)` — non-empty → `400 owned_rooms` with the
   sorted ids (this check runs **before** any confirmation check);
3. authorize: with a password, verify `currentPassword` (`400
   current_password_required`, `403 invalid_current_password`); without one,
   the typed username must match (`403 confirmation_mismatch`);
4. delete every session record and its index entries;
5. delete the account row (which also removes the name key, identities, and
   OIDC links per the store's account deletion);
6. delete the current session; answer `200 {ok:true}`.

**Resulting UI.** All tabs are logged out on their next request; the account
is gone. Rooms owned by the account must have been deleted first (the owner
can delete them from the room settings, or an admin can).

**Errors.** `400 owned_rooms` / `current_password_required`,
`401 unauthenticated`, `403 invalid_current_password` /
`confirmation_mismatch`, `500`.

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant AD as AccountDialog
    participant M as mutations
    participant API as account_delete route
    participant AU as auth account
    participant ST as Store
    U->>AD: type username (+password) + Delete
    AD->>M: deleteAccount
    M->>API: DELETE /api/account
    API->>AU: delete_account
    AU->>ST: list_owned_rooms
    alt owns rooms
        AU-->>AD: 400 owned_rooms [ids]
        AD->>AD: show list, keep dialog open
    else clear
        AU->>AU: verify password or typed name
        AU->>ST: delete sessions + account
        AU-->>AD: 200 ok
        AD->>AD: fetchMe + router.push(/)
    end
```

---

## 9. Which identity a room join uses

Decided per `room:join` in `crates/realtime/src/dispatch/join.rs:
resolve_caller` and `crates/ws/src/inbound/join.rs:prepare_join`:

1. A session account resolved by `WsState::account_session` wins; the join
   ignores any `userId`/`userSecret` in the message. The account's presence
   name (display name, else username) fills `username` when the client sent
   none.
2. Otherwise the anonymous `userId` + `userSecret` pair is required; the
   server stores only a hash (`room:{id}:identity`) and verifies it on later
   joins and on REST calls that accept the pair.
3. Neither → `room:join:rejected identity_mismatch`.

Consequences documented elsewhere: room ownership is the caller's id at
creation (`OwnerKind::User` or `Anonymous`), so logging in after creating a
room anonymously leaves the anonymous id as the owner. Anonymous-owned rooms
are never listed in `GET /api/me/rooms`.

The `/player` and `/control` surfaces prefer an identity pair carried in the
URL hash (`#uid=&secret=`) over the session, so an owner can open a control
surface on a device without logging in; the hash is stripped immediately
(`web/src/composables/useHashIdentity.ts`).
