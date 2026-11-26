# SQL operations: accounts, identities, rooms, admin

Files: `crates/store/src/sql/accounts.rs`,
`crates/store/src/sql/identities.rs`, `crates/store/src/sql/rooms.rs`,
`crates/store/src/admin.rs`, `crates/store/src/cli_admin.rs`.

All methods here are `impl SqlStore` and `pub(crate)` unless marked otherwise.
They return `Result<_, SqlStoreError>`.

## Accounts (`sql/accounts.rs`)

### Helpers

| Item | Behaviour |
| --- | --- |
| `row_to_account(row: account::Model) -> StoredAccount` | Maps the row; `display_name` is filtered so an empty string becomes `None` |
| `lower_from_name_key(name_key) -> String` | Strips the `"user:name:"` prefix, else lowercases the whole key. Used to derive `username_lower` from a builder-produced claim key |
| `name_taken(db, lower) -> Result<bool>` | `SELECT ... WHERE username_lower = lower` |
| `uid_taken(db, uid) -> Result<bool>` | `find_by_id` |

### `claim_account(new: NewAccount<'_>) -> Result<ClaimOutcome, SqlStoreError>`

1. Derive `lower`; `name_taken` → `ClaimOutcome::NameTaken` (nothing written).
2. Insert `accounts` with `display_name = NULL`, `password_hash` from input,
   `site_role = "user"`, `disabled = false`.
3. On a unique violation: re-read the name. Still taken → `NameTaken`,
   otherwise the fresh uid collided → `UidCollision`. Other errors return
   `Db`.
4. Success → `Created`.

The re-read order is the same as the old Valkey Lua claim: name, then uid.

### Reads

| Method | Query |
| --- | --- |
| `lookup_uid(name_key) -> Option<String>` | `WHERE username_lower = <lower>`; returns `uid` |
| `load_account(uid) -> Option<StoredAccount>` | `find_by_id` |

### OIDC claim and reads

`lookup_identity(provider, sub) -> Option<String>` (public on `SqlStore`) reads
`identities` by composite key and returns `uid`.

`claim_oidc_account(new: NewOidcAccount<'_>) -> ClaimOidcOutcome`:

1. `name_taken` → `NameTaken`; `uid_taken` → `UidCollision`; existing
   `(provider, subject)` → `IdentityTaken`.
2. One transaction inserts the account row (`password_hash = ""`,
   `site_role = "user"`, `disabled = false`) and the identity row.
3. On a unique violation the transaction is unwound and the loser re-reads in
   this order: name taken → `NameTaken`, uid taken → `UidCollision`, else
   `IdentityTaken`. A non-unique error returns `Db`.

`load_identities(uid) -> Vec<String>` selects `identities` rows for the uid,
maps to provider names, sorts and dedups.

### Writes and forwards

| Method | Behaviour |
| --- | --- |
| `create_account(username, password_hash)` | `repos::accounts::register_account(self, ...)` |
| `find_by_username(username)` | `repos::accounts::find_account_by_name(self, ...)` |
| `find_by_uid(uid)` | `load_account(uid)` |
| `set_disabled(uid, disabled)` | Load, mutate `disabled`, `UPDATE`; absent row is a silent no-op |
| `password_hash(uid)` | `load_account(uid).map(|row| row.password_hash)` |
| `set_password_hash(uid, hash)` | Load, set, `UPDATE`; absent row no-op |
| `set_display_name(uid, Option<&str>)` | Load, set (`None` or empty → `NULL`), `UPDATE`; absent row no-op |
| `delete_account(uid) -> bool` | Absent → `false`. Otherwise one transaction: `DELETE FROM identities WHERE uid = ...`, then `DELETE FROM accounts WHERE uid = ...`; returns `true` |

`delete_account` does not delete the account's rooms, sessions, or media. Room
and session cleanup is the caller's concern (the API's account-delete route).

## Identities (`sql/identities.rs`)

`link_identity(provider, sub, uid) -> LinkOutcome`:

1. `find_by_id((provider, sub))`.
2. Same `uid` → `AlreadyLinked`; other `uid` → `Conflict`.
3. Absent → insert a row with `created_at = utc_now_secs()`.
4. Unique violation (a concurrent attach) → re-read: same uid →
   `AlreadyLinked`, other uid → `Conflict`, vanished → `Linked`.

`unlink_identity(provider, uid) -> UnlinkOutcome`:

`DELETE FROM identities WHERE provider = ? AND uid = ?`. Normally this is one
row (the composite key is `(provider, subject)`); when several subjects of the
same provider point at the uid, all of them go. `rows_affected > 0` →
`Removed`, else `NoLink`.

## Rooms (`sql/rooms.rs`)

### `merge_live(record: DurableRoom) -> RoomState`

Loads `ephemeral_load(valkey, record.room_id)` when a Valkey handle exists
(`None` in SQL-only tests) and calls `merged`.

### Reads

| Method | Behaviour |
| --- | --- |
| `find_room(slug)` | Normalize; invalid → `Ok(None)`; `durable_load`; merge the live half |
| `list_owned_rooms(uid)` | `durable_list_owned`, merging each live half |
| `live_room_state(slug)` | Alias of `find_room` |

`find_room` does **not** use `room:index`; the SQL row is the existence check.

### `remove_room(room_id) -> ()`

Normalize; invalid → `Ok(())`; `durable_remove`. The Valkey key families are
removed by the delete path in `crates/realtime`, not here.

## Transactions: take the write lock up front

Rule: a SQL transaction that reads before it writes starts with
`begin_with_options(TransactionOptions { sqlite_transaction_mode: Some(Immediate), .. })`.
On SQLite that emits `BEGIN IMMEDIATE`, which takes the write lock when the
transaction starts, so a competing writer waits in the busy handler
(`busy_timeout`). A deferred `BEGIN` takes only a read lock first; its upgrade
to a write lock fails at once with `SQLITE_BUSY` ("database is locked") when
another connection has written meanwhile, and the busy timeout does not apply
to that case. Postgres ignores the SQLite mode and runs a plain `BEGIN`.

Audit (`crates/store`, every `begin`/`transaction` call):

- `rename_room`: reads, then writes. Immediate.
- `claim_oidc` (accounts): inserts only. The first insert takes the write lock,
  so deferred is safe.
- `delete_account` (accounts): deletes only, the existence read runs before
  the transaction. Deferred is safe.

Any new transaction that reads before it writes follows the rule.

### `rename_room(old_slug, new_slug, now_ms) -> RenameOutcome`

Runs in one `BEGIN IMMEDIATE` transaction (see the rule above).

1. Normalize both slugs: invalid old → `NotFound`, invalid new → `Taken`.
2. `BEGIN IMMEDIATE`; load the old row. Absent → rollback, `NotFound`.
3. Same slug (after normalization) → parse the record, rollback, merge the live
   half, return `Renamed`. The row is not modified, so a rename to the same
   slug does not force `permanent`.
4. New slug exists → rollback, `Taken`.
5. Parse the durable record; set `room_id = new_slug`, `permanent = true`,
   `updated_at = now_ms`.
6. `UPDATE rooms SET slug, state_json, permanent = true, updated_at WHERE slug
   = old_slug`.
7. Unique violation → rollback, `Taken`; other error → rollback, `Err`;
   `rows_affected != 1` → rollback, `NotFound`.
8. Commit. If a Valkey handle exists, `move_live_keys(old, new)` runs the
   `RENAME_LIVE_KEYS_SCRIPT` with the 11 keys listed in
   [04-valkey-scripts.md](04-valkey-scripts.md). Individual
   `viewer:{room}:{user}` capability keys are **not** copied on this path.
9. Merge the live half and return `Renamed(Box<RoomState>)`.

`RenameOutcome` (`repos/rooms.rs`): `Renamed(Box<RoomState>)`, `Taken`,
`NotFound`. Only `Renamed` changes anything.

### `sweep_candidates(empty_older_than_ms) -> Vec<RoomState>`

`WHERE empty_since_ms IS NOT NULL AND empty_since_ms <= cutoff`. Each row is
parsed (`DurableRoom`) and merged with its live half; an unparsable row logs
`warn!(room_id, "sql rooms: corrupt state, skipping")` and is skipped. No
ordering is applied.

The caller (`crates/realtime/src/room/lifecycle/sweep.rs`) rechecks each
candidate against live Valkey state before deleting.

## Admin (`admin.rs`, `cli_admin.rs`)

`SqlStore::list_accounts() -> Vec<StoredAccount>` selects every account row,
unsorted (the repo sorts). `display_name` empty strings are filtered to `None`.

`SqlStore::set_site_role(uid, role)` loads the row, sets `site_role`, updates;
absent row is a silent no-op.

Constants in `cli_admin.rs`:

| Constant | Value |
| --- | --- |
| `SITE_ROLE_ADMIN` | `"admin"` |
| `AUDIT_ADMIN_MAX_ENTRIES` | `10_000` |
| `SITE_ROLE_USER` (in `repos/accounts.rs`) | `"user"` |

`now_secs() -> u64` returns Unix seconds (0 on a pre-epoch clock error).
`CreateResult` is `Created { uid }` or `NameTaken`.
