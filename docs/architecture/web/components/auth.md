# Authentication forms and pages

Source: `web/app/components/auth/AuthModal.vue`,
`web/app/components/auth/AuthSignIn.vue`, `web/app/components/auth/PasswordForm.vue`,
`web/app/components/auth/AuthSignUp.vue`.

The login and register forms are used by the global modal only; the password
form is used by the account dialog. Each form validates locally with valibot, calls the REST wrapper, then
refreshes the session through `fetchMe()` (`GET /api/me`) and emits `success`;
the parent decides what happens next.

## `AuthModal.vue`

Purpose: the single global auth dialog hosting either form, with a link to
switch modes.

Props: none. Emits: none. Exposes: nothing.

Children: `Dialog`, `AuthSignIn`, `AuthSignUp`.

Store: `useAuthModalStore()` with `storeToRefs` → `open`, `mode`.

Computed:

- `title` — `'Log in'` when `mode === 'login'`, else `'Register'`.
- `description` — "Welcome back — log in to manage rooms and settings." or
  "Create an account to host rooms with a custom slug.".

Functions:

- `onOpenChange(next: boolean)` — on `false` calls `store.close()`. It is bound
  to `Dialog`'s `update:open`, so overlay click, Escape and the close control
  all close the modal without changing the route.
- `onSuccess()` — `store.takeAfterLogin()`, then `store.close()`; when a guarded
  route asked for a page, the modal then pushes it with `router.push`.

Template: `Dialog` with `:open`, `:title`, `:description`, `@update:open`. Body:
`AuthSignIn` (with `id-prefix="modal-login"`) when `mode === 'login'`, else
`AuthSignUp` (`id-prefix="modal-register"`); both listen to `@success`.
Below: a note with a `<button class="link-inline">` that calls
`store.setMode('register')` or `store.setMode('login')`.

Because the two forms have different `v-if`/`v-else` branches, switching mode
unmounts the current form and its local field state.

## `AuthSignIn.vue`

Purpose: username/password login plus the OIDC button.

Built from the uipkge Vue `auth-sign-in` block (`https://uipkge.dev/vue/blocks/auth-sign-in/`),
with what the app does not use removed: the card chrome (the modal is the card),
email, remember-me, forgot-password, GitHub/Google and the sign-up footer. The
OIDC row is the block's separator and button layout with one provider.

Props: `idPrefix?: string`. Emits: `success` (no payload). Exposes: nothing.

Children: `Label`, `Input`, `Button`, `Separator`, `Alert`.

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
`Retry-After`), otherwise the problem text. Errors render in an `Alert`
(`variant="destructive"`, `role="alert"`).

## `AuthSignUp.vue`

Purpose: local registration plus the same OIDC button.

Built from the uipkge Vue `auth-sign-up` block (`https://uipkge.dev/vue/blocks/auth-sign-up/`),
with what the app does not use removed: the card chrome, full name, email, the
confirm-password field, the terms gate, GitHub/Google and the sign-in footer.

Props: `idPrefix?: string`. Emits: `success`. Exposes: nothing.

Children: `Label`, `Input`, `Button`, `Separator`, `Alert`.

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

Children: `Button`, `Input`.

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

## Routes into the modal

There are no login or register pages. A header button opens the modal
(`openLogin()` / `openRegister()`). A guarded route (`/account`, `/admin`)
sends a logged-out visitor to `/` and calls `openLogin(to.fullPath)`
(`web/app/router/auth-guard.ts`); after a successful login, `onSuccess()`
pushes that page (`takeAfterLogin()`), and a plain login closes the modal.

## Flow

```mermaid
sequenceDiagram
    actor U as "User"
    participant F as "AuthSignIn"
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
    else guarded route
        P->>P: router.push(remembered page)
    end
```

The OIDC path bypasses all of this: the browser navigates to
`/api/auth/oidc/login`, the server redirects to the IdP, and the app is loaded
again afterwards with the new session cookie.
