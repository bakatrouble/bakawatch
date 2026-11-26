# identity — anonymous identity and password hashing

Files: `crates/realtime/src/identity/mod.rs` (116 lines),
`crates/realtime/src/identity/argon.rs` (151 lines).

Purpose: the anonymous `userId` + `userSecret` pair, its argon2id hash in the
`room:{id}:identity` HASH, and the `spawn_blocking` wrappers for every argon2id
call. The pair is for anonymous participants only; logged-in users identify by
session cookie. Possession of the secret is the identity.

Owns: no in-process state. Persistence is
`store.live.set_identity_hash(room_id, user_id, hash)` and
`store.live.identity_hash(room_id, user_id)`.

Depends on: `argon2`, `base64` (`URL_SAFE_NO_PAD`), `rand`, `thiserror`,
`bakawatch_store::valkey::StoreError`, `crate::room::security`
(`RoomSecurityError`, `apply_join_password`), `bakawatch_schema::room::RoomState`.

## identity/mod.rs

### Error type

`IdentityError` — `#[derive(Debug, Error)]`:

| Variant | Wire shape | Cause |
| --- | --- | --- |
| `Store(StoreError)` | `#[from]`, transparent | Valkey command failed. |
| `PasswordHash(argon2::password_hash::Error)` | `#[from]`, transparent | Stored PHC hash did not parse (only from `store_identity`; `verify_secret` maps it to `false`). |
| `Internal(String)` | `"hashing task failed: {0}"` | Blocking hash/verify task panicked or was cancelled. Callers fail closed. |

### Items

| Item | Signature | Purpose / effects |
| --- | --- | --- |
| `generate_secret` | `fn generate_secret() -> String` | 32 random bytes from the default RNG, base64url no-pad (43 chars). |
| `hash_secret` | `fn hash_secret(secret: &str) -> Result<String, argon2::password_hash::Error>` | argon2id, default parameters, fresh random salt; returns the PHC string (`$argon2id$...`). Synchronous and CPU-bound. |
| `stored_identity_matches` | `fn stored_identity_matches(hash: Option<&str>, secret: &str) -> bool` | `hash.is_some_and(|h| verify_secret(secret, h))`; `None` (no row) never matches. Used by moderation, deletion, settings, REST playlist auth. |
| `verify_secret` | `fn verify_secret(secret: &str, hash: &str) -> bool` | Constant-time verify via the argon2 crate. Malformed hash → `false`, no detail leaked. |
| `store_identity` | `async fn store_identity(store: &Store, room_id: &str, user_id: &str, secret: &str) -> Result<(), IdentityError>` | Hash off-thread (`argon::hash_secret_async`) then `set_identity_hash`. Rotates an existing row. Plaintext never reaches Valkey. |
| `verify_identity` | `async fn verify_identity(store: &Store, room_id: &str, user_id: &str, secret: &str) -> Result<bool, IdentityError>` | Reads the stored hash; `Ok(false)` for an unknown user (no enumeration signal beyond that); verification off-thread. Blocking failure is `Err`, never `Ok(false)`. |

## identity/argon.rs

Purpose: keep argon2id (hundreds of ms, CPU-bound) off async workers. Every
call on the join and HTTP auth paths goes through `tokio::task::spawn_blocking`.

| Item | Signature | Purpose |
| --- | --- | --- |
| `blocking_failed` | `fn blocking_failed(error: &JoinError) -> String` | Shared message: `argon2 blocking task failed: {error}`; carries no secret or hash. |
| `identity_join_error` | `fn identity_join_error(&JoinError) -> IdentityError` | Maps to `IdentityError::Internal`. |
| `room_security_join_error` | `fn room_security_join_error(&JoinError) -> RoomSecurityError` | Maps to `RoomSecurityError::Hash`. |
| `blocking` | `async fn blocking<F, T>(f: F) -> Result<T, JoinError>` | `spawn_blocking(f).await`. Only errors when the task panics or is cancelled. |
| `hash_secret_async` | `async fn hash_secret_async(secret: &str) -> Result<String, IdentityError>` | Owns the secret, hashes on the blocking pool, maps sync hashing failure to `IdentityError::Internal("secret hashing failed: ...")`. |
| `verify_secret_async` | `async fn verify_secret_async(secret: &str, hash: &str) -> Result<bool, IdentityError>` | Off-thread verify. `Ok(false)` for wrong secret or malformed hash; `Err` only for a failed task. |
| `hash_join_password` | `fn hash_join_password(password: &str) -> Result<(String, Option<String>), RoomSecurityError>` | argon2id PHC string plus its salt string. Empty password is rejected by callers, not here. |
| `verify_phc` | `fn verify_phc(given: &str, stored: &str) -> bool` (private) | `Argon2::verify_password(...).is_ok()`. |
| `set_join_password` | `fn set_join_password(state: &mut RoomState, password: &str, now_ms: i64) -> Result<(), RoomSecurityError>` | Sync path. Rejects empty password, hashes, then `room::security::apply_join_password` (enables the gate, stamps the time, bumps `admissionVersion`). |
| `verify_join_password` | `fn verify_join_password(state: &RoomState, given: &str) -> bool` | Sync join-password check; `false` when no password is set. Used by `dispatch::join::check_password`. |
| `set_join_password_async` | `async fn set_join_password_async(state: &mut RoomState, password: &str, now_ms: i64) -> Result<(), RoomSecurityError>` | Same semantics off-thread; no caller since the settings write moved to `room::settings::validate::hash_join_change`, which hashes with `hash_join_password` on the blocking pool. |
| `verify_join_password_async` | `async fn verify_join_password_async(state: &RoomState, given: &str) -> Result<bool, RoomSecurityError>` | Off-thread join-password check; `Err` fails closed. Not called inside this crate or by `bakawatch-ws`/`bakawatch-api` (grep: no call sites); the join path uses the sync variant below. |

Side effects: writes `room:{id}:identity`; mutates room state (join-password
fields and `admissionVersion`) in the `set_*` functions. No fan-out — callers
publish `room:snapshot` / `room:admission:changed`.

Usage note: `set_join_password` (sync) and `verify_join_password_async` have no
call sites in the workspace; `set_join_password_async` is used by
`room::settings::validate::hash_join_change`, and `verify_join_password` (sync) is
used by `dispatch::join::check_password`, which runs inside the room CAS
closure (see [dispatch.md](dispatch.md)).

Workers: `blocking` schedules one `spawn_blocking` closure per call; there is
no long-lived loop here.
