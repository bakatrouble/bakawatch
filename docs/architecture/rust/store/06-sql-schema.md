# SQL backend: connection, entities, migrations

Files: `crates/store/src/sql/mod.rs`,
`crates/store/src/sql/entities/{mod,account,identity,room,audit}.rs`,
`crates/store/src/sql/migration/{mod,m20261119_000001_init,m20261120_000001_account_display_name}.rs`,
`crates/store/src/sql/audit_log.rs`.

`SqlStore` holds the durable operations as crate-private inherent methods. The
public surface is the repo structs in `repos/` (see
[08-repos-durable.md](08-repos-durable.md)). The ephemeral halves stay in
Valkey through the `valkey: Option<Store>` field.

## `SqlStore`

```rust
#[derive(Clone)]
pub struct SqlStore {
    db: DatabaseConnection,
    valkey: Option<Store>,
}
```

`Debug` prints only whether a Valkey handle is attached (`finish_non_exhaustive`).

| Method | Signature | Behaviour |
| --- | --- | --- |
| `connect` | `async fn connect(database_url: &str, valkey: Store) -> Result<Self, SqlStoreError>` | Opens the database, runs migrations, stores the Valkey handle |
| `connect_sql_only` | `async fn connect_sql_only(database_url: &str) -> Result<Self, SqlStoreError>` | Same without Valkey; tests only. Valkey-backed halves then fail with `SqlStoreError::Unavailable` |
| `db` | `fn db(&self) -> &DatabaseConnection` | Raw handle for migration tests and debugging |
| `merge_live` | `async fn merge_live(&self, record: DurableRoom) -> Result<RoomState, SqlStoreError>` (`sql/rooms.rs`) | Loads the live half when a Valkey handle exists, else merges with `None` |

## URL handling (`sql/mod.rs`)

`connect_db(database_url)` trims the URL and dispatches on the scheme:

* `sqlite:` → `connect_sqlite`;
* `postgres://` → `connect_postgres`;
* anything else → `SqlStoreError::Config("only sqlite: and postgres:// URLs are supported: ...")`.

### SQLite path

1. `sqlite_file_path(url)` derives the file path (`sqlite:` prefix and an
   optional `//` stripped; `?`/`#` suffix removed; empty or `:memory:` → `None`).
2. Parent directories are created when the path has a parent.
3. `with_create_mode(url)` appends `?mode=rwc` (or `&mode=rwc`) unless the URL
   already contains `mode=`.
4. Migrations run on a dedicated `max_connections(1)` connection (DDL must not
   be spread over a pool; a stale-schema connection can fail with "index
   already exists").
5. When the URL contains `mode=memory`, that single migration connection
   becomes the whole store (an in-memory database dies when its last connection
   closes).
6. Otherwise the migration connection is closed and the runtime pool opens with
   `max_connections(8)`.

`sqlx_logging` is disabled on both pools.

### Postgres path

The database must already exist. A pool with `max_connections(8)` connects and
`Migrator::up` brings an empty database to head; re-runs are no-ops through
`seaql_migrations`.

## Schema

Two migrations exist, one file each under `sql/migration/` (`mod.rs` holds the
`Migrator` and the shared accounts columns; the list below is what
`Migrator::migrations()` returns). `Migrator::migrations()` returns, in order:

1. `m20261119_000001_init` — creates `accounts`, `identities`, `rooms`,
   `audits` and their indexes.
2. `m20261120_000001_account_display_name` — `ALTER TABLE accounts ADD COLUMN
   display_name TEXT` (nullable). `down` drops the column.

All column types are portable: `string` (TEXT), `text`, `boolean`,
`big_integer`, and an autoincrement big-integer audit key. No JSON column type
is used; room records ride as TEXT on both backends. Only the plain unique
`username_lower` column index provides the case-insensitive claim — no
expression index and no dialect-specific `AUTOINCREMENT`.

### Tables

`accounts` (`sql/entities/account.rs`):

| Column | Type | Constraints |
| --- | --- | --- |
| `uid` | TEXT | primary key, `auto_increment = false` |
| `username` | TEXT | not null; display case preserved |
| `username_lower` | TEXT | not null; unique index `idx_accounts_username_lower` |
| `display_name` | TEXT | nullable; added by the second migration |
| `password_hash` | TEXT | not null; argon2id PHC string, empty for OIDC-only rows |
| `site_role` | TEXT | not null; `user` or `admin` |
| `disabled` | BOOLEAN | not null |
| `created_at` | TEXT | not null; unix seconds as a string |

`identities` (`sql/entities/identity.rs`):

| Column | Type | Constraints |
| --- | --- | --- |
| `provider` | TEXT | composite primary key, first column |
| `subject` | TEXT | composite primary key, second column |
| `uid` | TEXT | not null; index `idx_identities_uid` |
| `created_at` | TEXT | not null; unix seconds as a string |

The `local` login method is derived from the password hash, never stored here.

`rooms` (`sql/entities/room.rs`):

| Column | Type | Constraints |
| --- | --- | --- |
| `slug` | TEXT | primary key |
| `owner_id` | TEXT | not null; index `idx_rooms_owner` |
| `owner_kind` | TEXT | not null; `"user"` or `"anonymous"` |
| `permanent` | BOOLEAN | not null |
| `display_name` | TEXT | nullable |
| `empty_since_ms` | BIGINT | nullable; index `idx_rooms_empty_since` |
| `state_json` | TEXT | not null; the `DurableRoom` half |
| `revision` | BIGINT | not null, default `0`; durable CAS fence |
| `created_at` | BIGINT | not null; unix millis |
| `updated_at` | BIGINT | not null; unix millis |

`audits` (`sql/entities/audit.rs`):

| Column | Type | Constraints |
| --- | --- | --- |
| `id` | BIGINT | primary key, autoincrement; append order |
| `entry` | TEXT | not null; opaque JSON |

`seaql_migrations` is SeaORM's own bookkeeping table (version, applied time).

### ER diagram

```mermaid
erDiagram
  accounts ||--o{ identities : "uid (logical)"
  accounts ||--o{ rooms : "owner_id (logical, ownerKind=user)"
  accounts {
    string uid PK
    string username
    string username_lower UK
    string display_name
    string password_hash
    string site_role
    boolean disabled
    string created_at
  }
  identities {
    string provider PK
    string subject PK
    string uid
    string created_at
  }
  rooms {
    string slug PK
    string owner_id
    string owner_kind
    boolean permanent
    string display_name
    bigint empty_since_ms
    string state_json
    bigint revision
    bigint created_at
    bigint updated_at
  }
  audits {
    bigint id PK
    string entry
  }
  seaql_migrations {
    string version PK
    bigint applied_at
  }
```

Both relations are **logical only**: no foreign keys are declared in the
migration. `identities.uid` is matched by `load_identities`/`delete_account`;
`rooms.owner_id` is only meaningful when `owner_kind = 'user'` (anonymous
owners store a browser id). Rows are not cascaded: account deletion removes
`identities` rows in the same transaction and does not touch rooms.

## Unique-violation detection

```rust
pub(crate) fn is_unique_violation(err: &sea_orm::DbErr) -> bool
```

Matches the message text: `"UNIQUE constraint failed"` (SQLite) or
`"duplicate key"` (Postgres). Used to turn a lost claim race into a readable
outcome (slug taken, name taken, uid collision) by re-reading.

## Audit log (`sql/audit_log.rs`)

```rust
pub(crate) async fn append_entry(db: &DatabaseConnection, entry_json: &str) -> Result<(), SqlStoreError>
```

1. `INSERT INTO audits (entry) VALUES (...)` (`id` autoincrement).
2. Trim to the newest 10 000 rows with the unprefixed statement:

```sql
DELETE FROM audits WHERE id NOT IN (SELECT id FROM audits ORDER BY id DESC LIMIT 10000)
```

`10000` comes from `crate::cli_admin::AUDIT_ADMIN_MAX_ENTRIES`.

`SqlStore::append_audit(entry_json)` forwards to it;
`SqlStore::list_audit(offset, limit)` selects `ORDER BY id ASC` with
`offset`/`limit`, oldest first, returning the raw entry strings.

The cap is enforced after the insert, so the table can briefly hold one row
more than the cap.
