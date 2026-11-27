# `bakawatch-auth` — authentication procedures

Crate path: `crates/auth`. Package `bakawatch-auth`, version 0.1.0.

The crate holds account rules, local password checks, the login throttle, OIDC
config/flows, identity link helpers, session login rules and the Valkey session
store adapter. It has no axum handlers, no routing, no cookies and no session
store of its own beyond the `tower-sessions` adapter; the HTTP layer is
`bakawatch-api`.

## Files

| File | Contents |
| --- | --- |
| [01-accounts-caller.md](01-accounts-caller.md) | `account/` (`mod.rs`: change password, delete account, display name, `me_view`; `display.rs`: display-name rules), `account` (change password, delete account, display name, `me_view`), `caller.rs` (session → `Caller`) |
| [02-local.md](02-local.md) | `local/mod.rs` (username/password rules, argon2id), `local/flow.rs` (register/login/logout), `local/hash_async.rs` (off-thread hashing), `throttle.rs` (store-backed login throttle) |
| [03-oidc.md](03-oidc.md) | `oidc/mod.rs` (no-proxy client), `flow.rs`, `provider.rs`, `link.rs`, `complete.rs`; OIDC login and link sequence diagrams |
| [04-session-admin.md](04-session-admin.md) | `session/mod.rs`, `session/store.rs`, `session/accounts.rs`, `admin/mod.rs`, `admin/create.rs`, `config.rs`, `test_helpers.rs`; session and password sequence diagrams |

## Module map

```mermaid
flowchart TD
    lib["lib.rs"] --> account["account.rs"]
    account --> display["account/display.rs"]
    lib --> admin["admin/mod.rs"]
    lib --> caller["caller.rs"]
    lib --> config["config.rs"]
    lib --> local["local/"]
    lib --> oidc["oidc/"]
    lib --> session["session/"]
    lib --> throttle["throttle.rs"]
    lib --> helpers["test_helpers.rs (test-helpers feature)"]
    account --> accounts
    account --> caller
    account --> local
    account --> session
    admin --> caller
    admin --> session
    admin --> create["admin/create.rs"]
    local --> flow["local/flow.rs"]
    local --> hash["local/hash_async.rs"]
    flow --> session
    flow --> throttle
    oidc --> complete["oidc/complete.rs"]
    oidc --> flow2["oidc/flow.rs"]
    oidc --> provider["oidc/provider.rs"]
    oidc --> link["oidc/link.rs"]
    complete --> session
    complete --> caller
    session --> store["session/store.rs"]
    session --> accounts2["session/accounts.rs"]
```

## Dependencies

From `crates/auth/Cargo.toml`: `bakawatch-schema`, `bakawatch-store`,
`bakawatch-telemetry`, `argon2`, `thiserror`, `tower-sessions`, `futures-util`,
`reqwest`, `http`, `oauth2`, `openidconnect`, `serde`, `serde_json`, `time`,
`async-trait`, `tracing`, `rpassword`, `tokio`. Optional, only with the
`test-helpers` feature: `axum`, `base64`, `hmac`, `sha2`.

The crate never depends on axum in production builds. HTTP status mapping lives
in `bakawatch-api`.

## `lib.rs`

Module declarations only: `account`, `accounts`, `admin`, `caller`, `config`,
`local`, `oidc`, `session`, `throttle`, and `test_helpers` behind
`#[cfg(feature = "test-helpers")]`. No items.

## Constants

| Constant | Location | Value |
| --- | --- | --- |
| `SESSION_TTL_DAYS` | `session/mod.rs` | `30` |
| `SESSION_USER_KEY` | `session/mod.rs` | `"uid"` |
| `PASSWORD_MIN_LEN_FLOOR` | `local/mod.rs` | `8` |
| `MAX_ACCOUNT_DISPLAY_NAME_LEN` | `account/display.rs` | `64` |
| `AUDIT_ACTOR_CLI` | `admin/create.rs` | `"cli"` |
| `AUDIT_ACTION_CREATE` / `AUDIT_ACTION_PROMOTE` | `admin/create.rs` | `"admin.create"` / `"admin.promote"` |

## Workers seen

| File | Function | Task |
| --- | --- | --- |
| `crates/auth/src/local/hash_async.rs` | `blocking` | `tokio::task::spawn_blocking` per password hash/verify (argon2id is CPU-bound). |
| `crates/auth/src/test_helpers.rs` | `spawn_idp` | `tokio::spawn` serving the fake IdP (only with the `test-helpers` feature). |

## Related docs

[`../../../../docs/telemetry.md`](../../../../docs/telemetry.md) (redaction of
user ids in auth log lines), [`../api/03-routes-auth.md`](../api/03-routes-auth.md)
(the handlers that call into this crate).
