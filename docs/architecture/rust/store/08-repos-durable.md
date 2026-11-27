# Durable repositories

Files: `crates/store/src/repos/mod.rs`, `crates/store/src/repos/accounts.rs`,
`crates/store/src/repos/identities.rs`, `crates/store/src/repos/rooms.rs`,
`crates/store/src/repos/audit.rs`, `crates/store/src/repos/admin.rs`.

`repos/mod.rs` re-exports the eleven repo structs. Its doc comment still says
"repository traits"; the code is concrete structs with inherent methods and no
trait objects.

## `AccountsRepo` (`repos/accounts.rs`)

```rust
pub struct AccountsRepo {
    pub(crate) sql: SqlStore,
    pub(crate) cache: valkey::Store,
}
```

### Row and input types

`StoredAccount`:

| Field | Type | Meaning |
| --- | --- | --- |
| `uid` | `String` | Random id; the `user:{uid}` key suffix |
| `username` | `String` | As registered, case preserved |
| `display_name` | `Option<String>` | `displayName`; `None` when unset or empty |
| `password_hash` | `String` | argon2id PHC string; empty for OIDC-only |
| `site_role` | `String` | `user` or `admin` |
| `disabled` | `bool` | Disabled accounts cannot log in |
| `created_at` | `String` | Unix seconds as a string |

`StoredAccount::into_view(self) -> AccountView` drops the hash and sets
`has_password = !password_hash.is_empty()`. `AccountView` is defined in
`crates/schema/src/account.rs` and is not serde-serialisable.

`NewAccount<'a>` (all borrowed): `uid`, `username`, `password_hash`,
`created_at`. Callers pass the username as typed; the store derives the
lowercase claim itself.

`ClaimOutcome`: `Created`, `NameTaken`, `UidCollision`.

### Pure helpers

| Function | Behaviour |
| --- | --- |
| `username_lower(username) -> String` | `username.to_lowercase()`; the stored `username_lower` and the lookup key |
| `new_uid() -> String` | 16 random bytes (`rand::rng().fill_bytes`), base64url without padding (22 chars) |
| `utc_now_secs() -> String` | Unix seconds as a string; `map_or_default` so a clock error gives `""` |

### `register_account(store, username, password_hash) -> Result<RegisterOutcome, SqlStoreError>`

Loops forever: generate a uid, call `claim_account` with the username.
`Created` returns the uid, `NameTaken` returns, `UidCollision` retries with a
fresh uid. Username validation is not done here (see
`crates/auth/src/local/mod.rs::validate_username`, which uses
`USERNAME_MIN_LEN`/`USERNAME_MAX_LEN`).

`RegisterOutcome`: `Created { uid }`, `NameTaken`.

### `find_account_by_name(store, username) -> Result<Option<StoredAccount>, SqlStoreError>`

`lookup_uid(username)`, then `load_account`; an unclaimed name gives `None`.

### Methods

| Method | Backend | Behaviour |
| --- | --- | --- |
| `create_account(username, password_hash)` | SQL | `register_account` |
| `find_by_username(username)` | SQL | Case-insensitive lookup, projected to `AccountView` |
| `find_by_uid(uid)` | SQL | Row by uid, projected to `AccountView` |
| `set_disabled(uid, disabled)` | SQL | Overwrite flag |
| `password_hash(uid)` | SQL | PHC string, `None` when absent |
| `set_password_hash(uid, hash)` | SQL | Overwrite hash |
| `set_display_name(uid, Option<&str>)` | SQL | Overwrite; `None` clears |
| `delete_account(uid) -> bool` | SQL | Row plus its identity rows, one transaction; `true` when a row was removed |
| `track_session(uid, sid)` | Valkey | `session_index_add`: SADD + EXPIRE on `user:{uid}:sessions` |
| `live_session_ids(uid)` | Valkey | SMEMBERS of the index |
| `forget_session(uid, sid)` | Valkey | SREM from the index |

## `IdentitiesRepo` (`repos/identities.rs`)

```rust
pub struct IdentitiesRepo { pub(crate) sql: SqlStore }
```

Constants: `OIDC_PROVIDER = "oidc"`, `OIDC_IDENTITY_MEMBER = "oidc"`,
`USERNAME_MIN_LEN = 3`, `USERNAME_MAX_LEN = 32`.

`NewOidcAccount<'a>`: `name_key`, `user_key`, `identities_key`, `provider`,
`subject`, `uid`, `username`, `created_at`.

Outcomes: `ClaimOidcOutcome { Created, NameTaken, UidCollision, IdentityTaken }`,
`LinkOutcome { Linked, AlreadyLinked, Conflict }`,
`UnlinkOutcome { Removed, NoLink }`.

### Username derivation

```rust
fn sanitize_candidate(raw: &str) -> String
```
Keeps ASCII alphanumerics plus `_`, `.`, `-`, taking at most 32 chars.

```rust
pub fn derive_username(preferred_username: Option<&str>, sub: &str) -> String
```
1. Sanitize `preferred_username` (or `""`); `>= 3` chars → use it.
2. Else sanitize `sub`, cap at `32 - len("oidc-") = 27`; `>= 3` chars →
   `oidc-{sub}`.
3. Else `"oidc-user"`.

```rust
pub fn suffixed(base: &str, n: u32) -> String
```
Truncates `base` to `32 - len("-{n}")` chars and appends `-{n}`.

### `find_or_create_account(store, preferred_username, sub)`

Return type: `Result<FindOrCreateOutcome, FindOrCreateError<SqlStoreError>>`.

`FindOrCreateOutcome`: `Found { account }`, `Created { account }`.
`FindOrCreateError<E>`: `Store(E)`, `UsernameExhausted`, `RowMissing`.

1. `lookup_identity("oidc", sub)`; if a uid comes back, `load_account`; a live
   row → `Found`.
2. Derive the base username, then `for attempt in 0..64`: `attempt == 0` uses
   the base, later attempts use `suffixed(&base, attempt + 1)` (`-2` … `-65`).
3. Each attempt generates a uid and calls `claim_oidc_account`:
   * `Created` → load the row (a missing row is `RowMissing`) → `Created`;
   * `NameTaken` / `UidCollision` → next attempt;
   * `IdentityTaken` → re-read the link and the account; missing either is
     `RowMissing`; otherwise `Found`.
4. Exhausting 64 attempts → `UsernameExhausted`.

No email is used for matching; the email claim is not an input.

### Methods

| Method | Backend | Behaviour |
| --- | --- | --- |
| `find_or_create_account(preferred_username, sub)` | SQL | The flow above |
| `lookup_identity(provider, sub)` | SQL | `Option<uid>` |
| `load_identities(uid)` | SQL | Provider names, sorted |
| `load_account(uid)` | SQL | `Option<AccountView>` |
| `claim_oidc_account(new)` | SQL | Atomic account + link claim |
| `link_identity(provider, sub, uid)` | SQL | Attach a link |
| `unlink_identity(provider, uid)` | SQL | Detach |

## `RoomsRepo` (`repos/rooms.rs`)

```rust
pub struct RoomsRepo { pub(crate) sql: SqlStore }
```

`RoomRegistration<'a>`: `slug`, `owner_id`, `owner_kind: OwnerKind`,
`permanent: bool`, `display_name: Option<&'a str>`, `now_ms: i64`.
Custom-slug rooms are permanent; random-slug rooms are temporary.

`RenameOutcome`: `Renamed(Box<RoomState>)`, `Taken`, `NotFound`.

| Method | Behaviour |
| --- | --- |
| `find_room(slug) -> Option<RoomState>` | Durable row merged with the live half |
| `list_owned_rooms(uid) -> Vec<RoomState>` | User-owned rows for the uid, each merged |
| `remove_room(room_id)` | Delete the durable row only |
| `rename_room(old, new, now_ms) -> RenameOutcome` | Transactional move, marks permanent, relocates live keys |
| `sweep_candidates(empty_older_than_ms) -> Vec<RoomState>` | Rows empty at or before the cutoff, merged |
| `live_room_state(slug) -> Option<RoomState>` | Alias of `find_room` |

Rows are written only by the claim path (`LiveRoomsRepo::claim_record`,
below). The SQL contract checks write rows through `claim_room`, which runs
the same durable insert transaction (`insert_durable`).

Call sites observed: `rename_room` in `crates/realtime/src/room/settings/mod.rs`;
`sweep_candidates` in `crates/realtime/src/room/lifecycle/sweep.rs`;
`list_owned_rooms` in `crates/auth/src/account.rs` and
`crates/realtime/src/listing/owned_rooms.rs`.

Room creation writes the registry row through `LiveRoomsRepo::claim_slug`
(`crates/realtime/src/room/lifecycle/slugs.rs::claim_custom_slug` and
`claim_random_slug`), which writes the SQL row and the Valkey half. The row
shape is the one the claim path writes.

## `AuditRepo` (`repos/audit.rs`)

```rust
pub struct AuditRepo { pub(crate) sql: SqlStore }
```

| Method | Behaviour |
| --- | --- |
| `append_audit(&AuditEntry)` | Insert into `audits`, trim to 10 000 newest |
| `list_audit(offset, limit)` | Oldest-first page of `AuditEntry` values |

`AuditEntry` (`repos/audit.rs`) holds the actor, the `AuditAction` (from
`bakawatch-schema`), the target, and the time in unix seconds. The writers in
the auth and realtime crates build it; the store stores it in the typed
columns of `audits` (see [06-sql-schema.md](06-sql-schema.md)). The Valkey list
key `audit:admin` is unused.

## `AdminRepo` (`repos/admin.rs`)

```rust
pub struct AdminRepo {
    pub(crate) sql: SqlStore,
    pub(crate) cache: valkey::Store,
}
```

| Method | Backend | Behaviour |
| --- | --- | --- |
| `list_accounts() -> Vec<AccountView>` | SQL | All rows, sorted by `username.to_lowercase()` then `uid` |
| `find_by_name(username)` | SQL | Case-insensitive lookup |
| `find_by_uid(uid)` | SQL | Row by uid |
| `create_account(username, password_hash)` | SQL | `user` role |
| `create_admin(username, password_hash) -> CreateResult` | SQL | `create_account`, then `set_site_role(uid, "admin")`; `NameTaken` is returned unchanged so the caller can promote the existing account |
| `set_site_role(uid, role)` | SQL | Overwrite `site_role` |
| `set_disabled(uid, disabled)` | SQL | Overwrite flag |
| `password_hash(uid)` | SQL | PHC string |
| `set_password_hash(uid, hash)` | SQL | Overwrite |
| `set_display_name(uid, Option<&str>)` | SQL | Overwrite or clear |
| `delete_account(uid) -> bool` | SQL | Row plus identity rows |
| `lookup_identity(provider, sub)` | SQL | `Option<uid>` |
| `claim_oidc_account(new)` | SQL | Atomic claim |
| `load_identities(uid)` | SQL | Provider names |
| `append_audit(&AuditEntry)` | SQL | Insert + trim |
| `list_audit(offset, limit)` | SQL | Page of `AuditEntry` |
| `live_session_ids(uid)` | Valkey | SMEMBERS `user:{uid}:sessions` |
| `forget_session(uid, sid)` | Valkey | SREM |
| `revoke_sessions_fast(uid) -> u64` | Valkey | `REVOKE_SESSIONS_SCRIPT`: delete every indexed `session:{sid}`, delete the index, return the member count |
| `list_room_states() -> Vec<RoomState>` | SQL + Valkey | `load_durable` over every room (slug order), merged by `load_states` in one batch (one MGET for states, one for item keys) |

`REVOKE_SESSIONS_SCRIPT` (`crates/store/src/admin.rs`):

```lua
local members = redis.call("SMEMBERS", KEYS[1])
for _, sid in ipairs(members) do
  redis.call("DEL", NS .. "session:" .. sid)
end
redis.call("DEL", KEYS[1])
return #members
```

The key is `user:{uid}:sessions`; stale members cost a no-op `DEL` and still
leave. The return value is the member count (clamped non-negative on the
`Store` side).

`AdminRepo::list_accounts` reads SQL only.

`revoke_sessions` (private on `valkey::Store`, `store/admin.rs`) returns
`count.max(0) as u64` from the script's integer reply.
