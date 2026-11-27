# SQL operations: accounts, identities, rooms, admin

Files: `crates/store/src/sql/helpers/accounts.rs`,
`crates/store/src/sql/helpers/identities.rs`, `crates/store/src/sql/helpers/rooms.rs`,
`crates/store/src/sql/helpers/audit_log.rs`, `crates/store/src/repos/admin.rs`.

All methods here are `impl SqlStore` and `pub(crate)` unless marked otherwise.
They return `Result<_, SqlStoreError>`.

## Accounts (`sql/helpers/accounts.rs`)

### Helpers

| Item | Behaviour |
| --- | --- |
| `From<account::Model> for StoredAccount` (`sql/entities/account.rs`) | Maps the row; `display_name` is filtered so an empty string becomes `None` |
| `username_lower(username) -> String` (`repos/accounts.rs`) | The one normalization: `username.to_lowercase()`, stored as `username_lower` and used for every lookup |
| `SqlStore::name_taken(lower) -> Result<bool>` | `SELECT ... WHERE username_lower = lower` |
| `SqlStore::uid_taken(uid) -> Result<bool>` | `find_by_id` |

### `claim_account(new: NewAccount<'_>) -> Result<ClaimOutcome, SqlStoreError>`

1. Derive `lower`; `name_taken` → `ClaimOutcome::NameTaken` (nothing written).
2. Insert `accounts` with `display_name = NULL`, `password_hash` from input,
   `site_role = "user"`, `disabled = false`.
3. On a unique violation: re-read the name. Still taken → `NameTaken`,
   otherwise the fresh uid collided → `UidCollision`. Other errors return
   `Db`.
4. Success → `Created`.

The re-read order is the same as the old Valkey Lua claim: name, then uid.
`NewAccount` carries the username as typed; the claim derives
`username_lower` with `repos::accounts::username_lower` (Rust lowercasing;
SQLite's `LOWER()` only folds ASCII).

### Reads

| Method | Query |
| --- | --- |
| `lookup_uid(username) -> Option<String>` | `WHERE username_lower = username_lower(username)`; returns `uid` |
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
| `list_accounts() -> Vec<StoredAccount>` | Every account row, unsorted (the repo sorts); `StoredAccount::from` maps the row |
| `create_account(username, password_hash)` | Loop: fresh uid from `repos::accounts::new_uid`, `claim_account`; `UidCollision` retries, the other outcomes pass through |
| `find_by_username(username)` | `lookup_uid` then `load_account`; an unclaimed name returns `None` |
| `set_site_role(uid, role: SiteRole)` | Load, set `site_role`, `UPDATE`; absent row no-op |
| `find_by_uid(uid)` | `load_account(uid)` |
| `set_disabled(uid, disabled)` | Load, mutate `disabled`, `UPDATE`; absent row is a silent no-op |
| `password_hash(uid)` | `load_account(uid).map(|row| row.password_hash)` |
| `set_password_hash(uid, hash)` | Load, set, `UPDATE`; absent row no-op |
| `set_display_name(uid, Option<&str>)` | Load, set (`None` or empty → `NULL`), `UPDATE`; absent row no-op |
| `delete_account(uid) -> bool` | One `DELETE FROM accounts WHERE uid = ...`; `identities.uid` cascades, so the links go with it. Returns `rows_affected > 0` |

`delete_account` does not delete the account's rooms, sessions, or media. Room
and session cleanup is the caller's concern (the API's account-delete route).

## Identities (`sql/helpers/identities.rs`)

`link_identity(provider, sub, uid) -> LinkOutcome`:

1. `find_by_id((provider, sub))`.
2. Same `uid` → `AlreadyLinked`; other `uid` → `Conflict`.
3. Absent → insert a row with `created_at = OffsetDateTime::now_utc()`.
4. Unique violation (a concurrent attach) → re-read: same uid →
   `AlreadyLinked`, other uid → `Conflict`, vanished → `Linked`.

`unlink_identity(provider, uid) -> UnlinkOutcome`:

`DELETE FROM identities WHERE provider = ? AND uid = ?`. Normally this is one
row (the composite key is `(provider, subject)`); when several subjects of the
same provider point at the uid, all of them go. `rows_affected > 0` →
`Removed`, else `NoLink`.

## Transactions: take the write lock up front

Rule: a SQL transaction that reads before it writes starts with
`begin_with_options(TransactionOptions { sqlite_transaction_mode: Some(Immediate), .. })`.
On SQLite that emits `BEGIN IMMEDIATE`, which takes the write lock when the
transaction starts, so a competing writer waits in the busy handler
(`busy_timeout`). A deferred `BEGIN` takes only a read lock first; its upgrade
to a write lock fails at once with `SQLITE_BUSY` ("database is locked") when
another connection has written meanwhile, and the busy timeout does not apply
to that case. Postgres ignores the SQLite mode and runs a plain `BEGIN`.

`SqlStore::begin_write` (in `sql/mod.rs`) is the one place that opens these
transactions. Audit (`crates/store`, every transaction):

- Room registry (`sql/helpers/rooms.rs`): `insert_durable`, `commit_durable`,
  `delete_durable`, and `rename_room` all go through `SqlStore::begin_write`. Each reads
  before it writes (the fence, the existence check), so each is immediate.
- `claim_oidc` (accounts): inserts only. The first insert takes the write lock,
  so deferred is safe.
- `delete_account` (accounts): one delete; the children cascade in the
  database, so no transaction is opened here.

Any new transaction that reads before it writes follows the rule.

## Rooms (`sql/helpers/rooms.rs`, `sql/helpers/room_load.rs`, `sql/helpers/room_write.rs`)

The registry methods are thin: the batched loader, the row conversions, and
the transactional writer do the work. All of them are associated functions on
`SqlStore`, so every SQL operation hangs off the store type; the ones that run
inside a caller's transaction take that transaction instead of using `self.db`
(see [06-sql-schema.md](06-sql-schema.md) and
[05-room-record.md](05-room-record.md)).

### Loads

| Method | Behaviour |
| --- | --- |
| `load_durable(condition)` | `SqlStore::load_rooms`: the `rooms` rows matching the condition, in slug order, each with its children from four relation-loader queries (roles and items per room chunk, chapters and segments per item chunk; 400 keys per `IN (...)`) |
| `load_durable_room(slug)` | `SqlStore::load_room`: the single-room form |
| `merge_rows(rows)` | `load_states` with this handle's Valkey (one MGET for states, one for item keys) |

`find_room` does **not** use `room:index`; the SQL row is the existence check.

### Writes

| Method | Behaviour |
| --- | --- |
| `insert_durable(record)` | One `SqlStore::begin_write` transaction; `SqlStore::insert_room` (row at revision 0, roles, items, chapters, segments). A unique violation rolls back and returns `false` |
| `commit_durable(loaded, next)` | One `SqlStore::begin_write` transaction; `SqlStore::update_room`: the first statement is `UPDATE rooms SET <changed columns>, revision = loaded + 1 WHERE slug AND revision = loaded`; zero rows rolls back and returns `false` |
| `remove_room(room_id)` | Normalize; invalid → `Ok(())`; `delete_durable` |
| `delete_durable(slug)` | Exact-slug `DELETE FROM rooms` in one transaction; the foreign keys remove the children |

Item diffs inside `SqlStore::update_room`: removed items are deleted, new
items inserted,
changed items written with every column, moved items get their `position`
alone, and an item's chapter or segment rows are replaced only when that
list changed.

### `rename_room(old_slug, new_slug, now_ms) -> RenameOutcome`

1. Normalize both slugs: invalid old → `NotFound`, invalid new → `Taken`.
2. Same slug after normalization → read the row and return `Renamed` without a
   write (the row is not modified, so `permanent` is not forced).
3. `BEGIN` (`SqlStore::begin_write`); load the old row. Absent → rollback, `NotFound`.
4. New slug exists → rollback, `Taken`.
5. `UPDATE rooms SET slug = new, permanent = true, updated_at = now,
   revision = old + 1 WHERE slug = old`. The child tables reference `rooms.slug`
   with `ON UPDATE CASCADE`, so roles, items, chapters, and segments follow in
   the same statement. (The alternative, rewriting every child table, was not
   needed: both backends support the cascade.)
6. Unique violation → rollback, `Taken`; other error → rollback, `Err`;
   `rows_affected != 1` → rollback, `NotFound`.
7. Commit. With a Valkey handle, `move_live_keys(old, new, item_ids)` runs
   `RENAME_LIVE_KEYS_SCRIPT` with the 11 family keys and one resolved-key pair per
   item (see [04-valkey-scripts.md](04-valkey-scripts.md)). Individual
   `viewer:{room}:{user}` capability keys are **not** copied on this path.
8. Load the new row, merge, and return `Renamed(Box<RoomState>)`.

`RenameOutcome` (`repos/rooms.rs`): `Renamed(Box<RoomState>)`, `Taken`,
`NotFound`. Only `Renamed` changes anything.

### `sweep_candidates(empty_older_than_ms) -> Vec<RoomState>`

`load_durable` with `empty_since IS NOT NULL` and `empty_since <=
cutoff + 1 s` (served by `idx_rooms_empty_since`); the rows whose exact
millisecond value is `<= cutoff` are then kept and merged. The widened bound
is the SQLite text-order caveat of [06-sql-schema.md](06-sql-schema.md#timestamps):
a bound one second past the cutoff drops no due row, and the Rust check is exact.
The batch costs the same SQL queries as a single room. The caller
(`crates/realtime/src/room/lifecycle/sweep.rs`) rechecks each candidate against
the live Valkey state before deleting, because the column is written only on
durable changes and a room can have gained a participant since.

## Admin tables (`sql/helpers/accounts.rs`, `cli_admin.rs`)

The admin view is account SQL: `list_accounts` and `set_site_role` sit with the
account rows above. `list_accounts` returns the stored `SiteRole` in
`StoredAccount`; the wire string comes from `SiteRole::as_str`.

`cli_admin.rs` keeps the one constant and the outcome type:

| Item | Value / shape |
| --- | --- |
| `AUDIT_ADMIN_MAX_ENTRIES` | `10_000` (the audit append trims to this) |
| `CreateResult` | `Created { uid }` or `NameTaken` |

The session-revocation script is a Valkey operation: `REVOKE_SESSIONS_SCRIPT`
lives in `valkey/scripts.rs` beside the session write/save/delete scripts, and
`Store::revoke_sessions` (`store/admin.rs`) runs it.
