# Authentication forms and pages

Source: `web/src/components/auth/AuthModal.vue`,
`web/src/components/auth/LoginForm.vue`, `web/src/components/auth/PasswordForm.vue`,
`web/src/components/auth/RegisterForm.vue`, `web/src/pages/Login.vue`,
`web/src/pages/Register.vue`.

All three forms are shared between the global modal and the standalone route
pages. Each form validates locally with valibot, calls the REST wrapper, then
refreshes the session through `fetchMe()` (`GET /api/me`) and emits `success`;
the parent decides what happens next.

## `AuthModal.vue`

Purpose: the single global auth dialog hosting either form, with a link to
switch modes.

Props: none. Emits: none. Exposes: nothing.

Children: `UModal`, `LoginForm`, `RegisterForm`.

Store: `useAuthModalStore()` with `storeToRefs` → `open`, `mode`.

Computed:

- `title` — `'Log in'` when `mode === 'login'`, else `'Register'`.
- `description` — "Welcome back — log in to manage rooms and settings." or
  "Create an account to host rooms with a custom slug.".

Functions:

- `onOpenChange(next: boolean)` — on `false` calls `store.close()`. It is bound
  to `UModal`'s `update:open`, so overlay click, Escape and the close control
  all close the modal without changing the route.
- `onSuccess()` — `store.close()`; the route is left as it is ("success closes
  the dialog and stays put" per the file comment).

Template: `UModal` with `:open`, `:title`, `:description`, `@update:open`. Body:
`LoginForm` (with `id-prefix="modal-login"`) when `mode === 'login'`, else
`RegisterForm` (`id-prefix="modal-register"`); both listen to `@success`.
Below: a note with a `<button class="link-inline">` that calls
`store.setMode('register')` or `store.setMode('login')`.

Because the two forms have different `v-if`/`v-else` branches, switching mode
unmounts the current form and its local field state.

## `LoginForm.vue`

Purpose: username/password login plus the OIDC button.

Props: `idPrefix?: string`. Emits: `success` (no payload). Exposes: nothing.

Children: `UInput`, `UButton`, `UAlert`.

Store/composable and API: `useSession().fetchMe`; `useLoginMutation()` →
`POST /api/auth/login` with `{username, password}` (invalidates `['me']` on
success); `api.auth.startOidcLogin()` → `window.location.assign('/api/auth/oidc/login')`
(a full navigation; the endpoint 302s to the IdP).

State: `username`, `password` (v-model refs), `busy`, `error`.

Computed: `usernameId` / `passwordId` = `` `${idPrefix ?? 'login'}-username|password` ``
for label/input pairing.

Schema: `{ username: min 3 chars, password: min 1 char }` with the messages
"Username needs 3+ characters." / "Password is required.".

Functions:

- `onOidc()` — calls `api.auth.startOidcLogin()`; telemetry logs
  `auth.oidc-login started` before navigating.
- `onSubmit(): Promise<void>` — parses the schema; on failure joins the issue
  messages into `error` and returns without sending. Sets `busy`, clears
  `error`, awaits `loginMutation.mutateAsync(parsed.output)` then `fetchMe()`
  then emits `success`. A thrown error sets `error` to its message or
  "Login failed."; `busy` is cleared in `finally`. The entered password is not
  cleared on failure.

User actions:

| Element | Action |
| --- | --- |
| Form submit / "Log in" button | `onSubmit` as above |
| "Continue with OIDC" button | `onOidc` (full-page navigation) |

Server error mapping (`api/http/auth.ts`): 401 "Wrong username or password.",
403 `account_disabled` "This account is disabled.", 403 "Local accounts are
disabled.", 429 "Too many login attempts, try again in Ns." (from
`Retry-After`), otherwise the problem text. Errors render in a `UAlert`
(`color="error"`, `role="alert"`).

## `RegisterForm.vue`

Purpose: local registration plus the same OIDC button.

Props: `idPrefix?: string`. Emits: `success`. Exposes: nothing.

Children: `UInput`, `UButton`.

Composable/API: `useSession().fetchMe`; `useRegisterMutation()` →
`POST /api/auth/register`; `usePasswordMinLength()` (server minimum from
`GET /api/auth/policy`, floor constant until it loads); `api.auth.startOidcLogin()`.

State: `username`, `password`, `busy`, `error`.

Schema (computed so it follows the policy): username 3–32 chars matching
`/^[a-zA-Z0-9_.-]+$/`; password at least `minPassword` characters.

Functions:

- `onOidc()` — same OIDC navigation as the login form.
- `onSubmit(): Promise<void>` — validates; on failure prints joined messages.
  Otherwise `registerMutation.mutateAsync(...)`, `fetchMe()`, `emit('success')`.
  Errors set `error` (message or "Registration failed."), `busy` cleared in
  `finally`.

User actions: form submit / "Register"; "Continue with OIDC".

Server error mapping: 409 `username_taken`, 400 `password_too_short`,
400 `invalid_username`, other 400, 403 "Local accounts are disabled.".

## `PasswordForm.vue`

Purpose: add or change the local password from the account dialog.

Props: `hasPassword: boolean`. Emits: `saved` (no payload). Exposes: nothing.

Children: `UButton`, `UInput`.

Composable/API: `useChangePasswordMutation()` → `POST /api/account/password`
(invalidates `['me']`; other sessions are revoked, this one survives);
`usePasswordMinLength()`.

State: `currentPassword`, `newPassword`, `confirmPassword`, `busy`, `error`,
`done`.

Schema (computed): `currentPassword` is required only when `hasPassword`;
`newPassword` has `minLength(minPassword)` with message
``At least N characters.``.

Function `onSubmit(): Promise<void>`:

1. Sets `busy`, clears `error` and `done`.
2. If `newPassword !== confirmPassword`, sets "New passwords do not match.",
   clears `busy`, returns (no request).
3. Validates; on failure prints joined issue messages, clears `busy`, returns.
4. Awaits `changePasswordMutation.mutateAsync({ currentPassword: hasPassword ? currentPassword : undefined, newPassword })`.
5. On success sets `done` ("Password changed." / "Password added."), clears all
   three fields, emits `saved` (the account dialog answers with `fetchMe`).
6. Errors set `error` (message or "Password change failed."); `busy` cleared in
   `finally`.

Template: heading switches between "Change password" and "Add password"; the
current-password label renders only when `hasPassword`; the new-password label
shows the minimum; button text switches while busy. Error/done text are plain
`<p>` lines (red/green), not toasts.

Server mapping: 400 `current_password_required`, 400 `password_too_short`,
403 `invalid_current_password` "Current password is wrong.", 403 local auth
disabled.

## `pages/Login.vue`

Purpose: `/login` page. Opens the global auth modal on mount over the shell and
also renders a login form inline.

Props/emits/exposes: none.

Children: `LoginForm` only (plus `router-link` to register).

Stores/composables: `useRouter`, `useRoute`, `useAuthModalStore`,
`useSession().session`.

Functions:

- `redirectTarget(): string` — `route.query.redirect` when it is a string, else
  `'/'`.
- `onSuccess(): Promise<void>` — `router.push(redirectTarget())`. The inline
  form navigates immediately on success.
- `onMounted` → `authModal.openLogin()` (opens the modal).
- `watch(() => authModal.open, isOpen)` — when the modal closes, replaces the
  route with `redirectTarget()` if the session is logged in, else `'/'`. This
  is what keeps the URL off the dialog route when the user dismisses the modal
  (the inline form's own `onSuccess` has already navigated in the success case).

The inline `LoginForm` is rendered without `idPrefix`, so its input ids are
`login-username` / `login-password`. The modal form uses `modal-login-*`, so the
two forms do not collide while both are in the DOM.

## `pages/Register.vue`

Same shape as `Login.vue` without the redirect query:

- `onSuccess()` → `router.push('/')`.
- `onMounted` → `authModal.openRegister()`.
- `watch(open)` → on close `router.replace('/')`.
- Inline `RegisterForm` (default id prefix `register`), link to `/login`.

## Flow

```mermaid
sequenceDiagram
    actor U as "User"
    participant F as "LoginForm"
    participant M as "useLoginMutation"
    participant S as "session store"
    participant P as "parent (modal or page)"
    U->>F: submit username + password
    F->>F: valibot validate
    F->>M: mutateAsync
    M->>M: POST /api/auth/login
    M->>M: invalidate ['me']
    F->>S: fetchMe()
    S->>S: GET /api/me, set session + query cache
    F-->>P: emit success
    alt AuthModal
        P->>P: store.close()
    else Login page
        P->>P: router.push(redirect or /)
    end
```

The OIDC path bypasses all of this: the browser navigates to
`/api/auth/oidc/login`, the server redirects to the IdP, and the app is loaded
again afterwards with the new session cookie.
