# SQL backend: connection, entities, migrations, schema

Files: `crates/store/src/sql/mod.rs`,
`crates/store/src/sql/entities/{mod,account,identity,room,room_role,playlist_item,playlist_chapter,playlist_segment,audit,sponsor_block}.rs`,
`crates/store/src/sql/migration/{mod,m20261119_000001_init,m20261120_000001_account_display_name,m20261126_000001_room_columns,m20261127_000001_typed_columns,m20261128_000001_rename_empty_since,m20261129_000001_camel_item_source_kind}.rs`,
`crates/store/src/sql/helpers/{mod,accounts,identities,rooms,room_load,room_rows,room_write,audit_log}.rs`
(one module per entity; the room's internals split into load, rows, and write).
Under tests or the `test-helpers` feature, `crates/store/src/sql/contract/`
(`mod`, `checks`, `rename`) holds the behaviour suite.

`SqlStore` holds the durable operations as crate-private inherent methods. The
public surface is the repo structs in `repos/` (see
[08-repos-durable.md](08-repos-durable.md)). The ephemeral and resolved halves
stay in Valkey through the `valkey: Option<Store>` field.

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
| `connect_sql_only` | `async fn connect_sql_only(database_url: &str) -> Result<Self, SqlStoreError>` (`cfg(any(test, feature = "test-helpers"))`) | Test support: same without Valkey. Valkey-backed reads then read every room with no live half |
| `db` | `fn db(&self) -> &DatabaseConnection` | Raw handle for migration and schema tests |
| `load_durable(condition)` / `load_durable_room(slug)` | `pub(crate)` | Batched durable loads (see [05-room-record.md](05-room-record.md)) |
| `insert_durable`, `commit_durable`, `delete_durable` | `pub(crate)` | One write transaction each (`SqlStore::begin_write`) |
| `merge_rows(rows)` | `pub(crate)` | `load_states` with this handle's Valkey |

## URL handling (`sql/mod.rs`)

`connect_db(database_url)` trims the URL and dispatches on the scheme:

* `sqlite:` → `connect_sqlite`: creates the file and its parent directory,
  runs the migrations on one connection (`max_connections(1)`), then opens the
  pool (8 connections).
* `postgres://` → `connect_postgres`: the database must exist; migrations run
  on the pool.
* anything else → `SqlStoreError::Config`.

`migrate_steps(url, steps)` (test-helpers feature) opens a connection and
applies `steps` **pending** migrations (all when `None`). The migration tests
seed a database at an earlier schema with `Some(2)`, apply one more with
`Some(1)` to seed audit rows at the schema before the typed audit columns, and
finish with `None`.

### SQLite foreign keys

SQLite enforces foreign keys only when `PRAGMA foreign_keys` is on. sqlx's
`SqliteConnectOptions` sets it to `ON` by default
(`sqlx-sqlite/src/options/mod.rs`), and the connections this crate opens use
those defaults. The migration test checks `PRAGMA foreign_keys = 1` on the
migrated connection; the room-state tests check that an orphan item and an
orphan identity are refused.

## Migrations

Each migration is one file under `sql/migration/`; `mod.rs` holds the
`Migrator` and the shared accounts columns. Migrations are never edited once
released; a schema change adds a file. SeaORM records them in
`seaql_migrations`.

| # | Name | What it does |
| --- | --- | --- |
| 1 | `m20261119_000001_init` | Creates `accounts` (with `idx_accounts_username_lower`), `identities` (with `idx_identities_uid`), `rooms` (pre-split shape, with `idx_rooms_owner` on `owner_id` and `idx_rooms_empty_since`), and `audits`. |
| 2 | `m20261120_000001_account_display_name` | `ALTER TABLE accounts ADD COLUMN display_name` (nullable). |
| 3 | `m20261126_000001_room_columns` | Dissolves `rooms.state_json` (see below). Runs in one transaction on both backends (`use_transaction() -> Some(true)`). |
| 4 | `m20261127_000001_typed_columns` | Timestamp columns become `timestamp with time zone`; the audit JSON becomes typed columns (see below). One transaction. |

Migration 3, step by step (the migration is not deployed yet, so its new
columns already have their final types):

1. `ALTER TABLE rooms ADD COLUMN` for each new scalar, one statement per column
   (SQLite accepts one `ADD COLUMN` per `ALTER`): `creator_id`, `creator_kind`,
   `owner_updated_at` (`timestamp with time zone`), `youtube_iframe`,
   `sponsor_block` (native JSON), `join_password_enabled`,
   `join_password_updated_at` (`timestamp with time zone`),
   `join_password_hash`, `join_password_salt`, `admission_version`,
   `default_join_role`, `instance_id`. Each new `NOT NULL` column has a
   default.
2. Creates `room_roles`, `playlist_items` (with `idx_playlist_items_position`),
   `playlist_item_chapters`, and `playlist_item_sponsor_segments`, each with its
   foreign key.
3. Converts every `rooms.state_json` row (`convert_rooms`). The record is parsed
   with **frozen** serde structs in the migration file (`OldRoom`, `OldItem`, and
   their parts), which describe the JSON the previous code wrote. They are not
   the live schema types, so a later change to those cannot change what this
   migration reads. The SponsorBlock settings are copied as one JSON value
   (`SqlValue::Json`), not re-serialized text. The owner and join-password
   millis become `timestamp with time zone` values (`at_millis`). The
   `updated_at` millis are written to the `BIGINT` column that step 4 converts.
   Item durable fields come from the named keys of the old `extra` map;
   resolver keys (`ingestStatus`, `ingestError`, `playbackMode`, `playableUrl`,
   `mediaStreams`, `textTracks`, `audioTracks`, `unavailableTextTracks`,
   `defaultStreamId`, `isLive`, the bare `error`) are dropped.
4. Replaces `idx_rooms_owner` with `(owner_id, owner_kind)`.
5. `ALTER TABLE rooms DROP COLUMN state_json`.
6. Rebuilds `identities` with `uid REFERENCES accounts(uid) ON DELETE CASCADE`.
   SQLite cannot add a foreign key to an existing table, so the table is
   copied into `identities_rebuilt`, the old table dropped, and the copy
   renamed. Identities whose account no longer exists are deleted first (such
   a row can never sign in).

Migration 4 (`m20261127_000001_typed_columns`), step by step:

1. **Timestamps, deployed columns.** `rooms.created_at`, `rooms.updated_at`,
   and `rooms.empty_since_ms` were created as `BIGINT` unix millis by the init
   migration; `accounts.created_at` and `identities.created_at` as seconds in
   `TEXT`. Each one is converted the same way: a `<name>_tz` column is added
   (`timestamp with time zone`, `NOT NULL DEFAULT '1970-01-01T00:00:00Z'`, or
   nullable for `empty_since_ms`), every row is converted in Rust and written to
   it, the old column is dropped, and the new one is renamed to the old name.
   The conversion is in Rust because the SQL for a unix epoch differs between
   SQLite and Postgres; the DDL is the same on both. The index
   `idx_rooms_empty_since` is dropped before its column and recreated on the
   converted column.
2. **Unconvertible values.** A room millis value outside the date-time range
   fails the migration (this code writes them; it is corruption to stop on). An
   account or identity `created_at` that is not an integer becomes the epoch with
   a warning: the row is still the account or the link, and dropping it would
   lock the user out.
3. **Audit entries.** `audits.entry` (opaque JSON written by this code) becomes
   four columns: `actor`, `action` (both `TEXT NOT NULL DEFAULT ''`), `target`
   (`TEXT NOT NULL DEFAULT ''`), and `occurred_at` (`timestamp with time zone NOT
   NULL DEFAULT` the epoch). Each row is parsed with a frozen serde struct
   (`OldAudit`); its action must be one of the six strings the code wrote
   (`known_action`, a frozen list, not the live enum). A row that is not JSON,
   lacks a field, or has another action cannot be typed: it is **dropped** with a
   warning. The alternatives were a catch-all action (the log would hold text the
   code never writes) or keeping the raw entry (the typed reader would refuse it).
   `entry` is then dropped. The audit table has no foreign keys pointing at it,
   and its `id` keeps the order, so no rebuild is needed.

Migration 5 (`m20261128_000001_rename_empty_since`) renames
`rooms.empty_since_ms` to `rooms.empty_since`: the column has held an instant
since migration 4, and the `_ms` suffix named the integer it replaced. Rename
only; the values are unchanged and the `idx_rooms_empty_since` index follows its
column on both backends.

Migration 6 (`m20261129_000001_camel_item_source_kind`) rewrites the stored
`playlist_items.source_kind` values from `remote_url` and `local_file` to
`remoteUrl` and `localFile`, the camelCase wire spelling of `ItemSourceKind`.
Only the values change; `down` reverses them.

Migration 7 (`m20261130_000001_owner_roles`) makes owners rows of `room_roles`
with role `owner`. In order: a `room_roles` row with role `owner` whose user is
not the room's `owner_id` becomes `cohost` (a former owner kept the role after a
transfer); each `rooms.owner_id` gets an `owner` row, and an existing row for that
user is kept; the `idx_rooms_owner` index and the columns `owner_id`, `owner_kind`,
and `owner_updated_at` are dropped. `down` restores the columns (`owner_id` from the
room's first owner, `owner_kind` as `user`, `owner_updated_at` nullable).

Migration 8 (`m20261201_000001_cohost_role`) renames the room role `moderator` to
`cohost`: `room_roles.role` and `rooms.default_join_role` values change, the
columns do not. `down` maps them back. Live Valkey records written with
`moderator` before the rename still read as `cohost` (the `Role` serde alias).

Nothing is written to Valkey by the migrations. Every remote item reads as
`resolving` and resolves again on its first play. A `localFile` item reads as
`resolving` until its provider publishes `local-media:ready` again.

The migration is the only place the old JSON shapes are read; a rollback is not
provided (`down` is the SeaORM default error).

## Tables

Column types: `string` (TEXT), `text`, `boolean`, `big_integer`, `double`,
native JSON for `rooms.sponsor_block`, `timestamp with time zone` for every
instant, and an autoincrement big-integer audit key. The instants are
**date-times** on both backends, and the domain carries the same
`time::OffsetDateTime`, so the entities map straight through; see the timestamp
section below.

### `accounts` (`sql/entities/account.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `uid` | TEXT | primary key |
| `username` | TEXT | not null; display case preserved |
| `username_lower` | TEXT | not null; unique index `idx_accounts_username_lower` |
| `display_name` | TEXT | nullable |
| `password_hash` | TEXT | not null; argon2id PHC, empty for OIDC-only rows |
| `site_role` | TEXT | not null; `SiteRole` (`user` or `admin`) |
| `disabled` | BOOLEAN | not null |
| `created_at` | timestamp with time zone | not null; the account's creation instant |

### `identities` (`sql/entities/identity.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `provider` | TEXT | composite primary key (`provider`, `subject`) |
| `subject` | TEXT | composite primary key |
| `uid` | TEXT | not null; foreign key to `accounts(uid)` `ON DELETE CASCADE`; index `idx_identities_uid` |
| `created_at` | timestamp with time zone | not null; the link time (shown in the admin user list) |

### `rooms` (`sql/entities/room.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `slug` | TEXT | primary key; referenced by the child tables with `ON UPDATE CASCADE`, `ON DELETE CASCADE` |
| `creator_id` | TEXT | not null; the creator, who starts as an owner (owners are `room_roles` rows with role `owner`) |
| `creator_kind` | TEXT | not null; `OwnerKind` |
| `youtube_iframe` | BOOLEAN | nullable (`NULL` falls back to the server default) |
| `sponsor_block` | JSONB (`jsonb`) on Postgres; `jsonb_text` (TEXT affinity) on SQLite | nullable; `SponsorBlockSettings` JSON, `NULL` means defaults |
| `display_name` | TEXT | nullable |
| `permanent` | BOOLEAN | not null |
| `empty_since` | timestamp with time zone | nullable; the empty mark; index `idx_rooms_empty_since` (the sweep filter) |
| `join_password_enabled` | BOOLEAN | not null |
| `join_password_updated_at` | timestamp with time zone | nullable |
| `join_password_hash` | TEXT | nullable; PHC argon2id, server-side only |
| `join_password_salt` | TEXT | nullable; server-side only |
| `admission_version` | BIGINT | not null |
| `default_join_role` | TEXT | not null; `Role` (`owner`, `cohost`, or `guest`) |
| `instance_id` | TEXT | not null; the room instance uuid (canonical text). Set once at creation; the migration gives each converted room a fresh one |
| `revision` | BIGINT | not null, default `0`; durable CAS fence |
| `created_at` | timestamp with time zone | not null; room creation |
| `updated_at` | timestamp with time zone | not null; the last durable write |

### `room_roles` (`sql/entities/room_role.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `slug` | TEXT | primary key (part); foreign key to `rooms(slug)` cascading on update and delete |
| `user_id` | TEXT | primary key (part) |
| `role` | TEXT | not null; `Role` |

### `playlist_items` (`sql/entities/playlist_item.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `slug` | TEXT | primary key (part); foreign key to `rooms(slug)` cascading |
| `item_id` | TEXT | primary key (part) |
| `position` | BIGINT | not null; queue index, index `idx_playlist_items_position (slug, position)` |
| `name`, `source_url` | TEXT | not null |
| `source_kind` | TEXT | not null; `ItemSourceKind` (`remoteUrl` or `localFile`) |
| `duration_seconds`, `duration_ms` | DOUBLE | nullable |
| `thumbnail_url`, `author`, `imported_from_playlist_id` | TEXT | nullable |
| `local_media_id`, `local_mime_type` | TEXT | nullable |
| `local_size_bytes` | BIGINT | nullable |
| `local_origin_user_id` | TEXT | nullable |

### `playlist_item_chapters` and `playlist_item_sponsor_segments`

| Column | Type | Constraints |
| --- | --- | --- |
| `slug`, `item_id` | TEXT | primary key (part); foreign key to `playlist_items(slug, item_id)` cascading on update and delete |
| `ord` | BIGINT | primary key (part); index order within the item |
| `start_ms`, `end_ms` | BIGINT | not null |
| `title` (chapters) | TEXT | not null |
| `category` (segments) | TEXT | not null; `SponsorCategory` |
| `action_type` (segments) | TEXT | not null; `SponsorActionType` (`skip`) |

### `audits` (`sql/entities/audit.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `id` | BIGINT | primary key, autoincrement; append order |
| `actor` | TEXT | not null; the acting account's id, or `cli` |
| `action` | TEXT | not null; `AuditAction` (`admin.create`, `admin.promote`, `admin.set_role`, `admin.disable`, `admin.enable`, `room.delete`) |
| `target` | TEXT | not null; the account or room acted on |
| `occurred_at` | timestamp with time zone | not null; the instant the entry was recorded |

`seaql_migrations` is SeaORM's bookkeeping table.

## Entities: relations, domain enums, typed columns

`crates/store/src/sql/entities/` declares one entity per table. Every entity's
`Relation` enum and `Related` impls mirror the foreign keys above, and the
relation loaders use them (see [05-room-record.md](05-room-record.md)):

| Entity | Relation | Kind | Key |
| --- | --- | --- | --- |
| `account::Entity` | `Identities` | has many | `identities.uid` -> `accounts.uid` |
| `identity::Entity` | `Account` | belongs to | `identities.uid` -> `accounts.uid` |
| `room::Entity` | `RoomRoles`, `PlaylistItems` | has many | `slug` -> `rooms.slug` |
| `room_role::Entity` | `Room` | belongs to | `slug` -> `rooms.slug` |
| `playlist_item::Entity` | `Room` | belongs to | `slug` -> `rooms.slug` |
| `playlist_item::Entity` | `Chapters`, `SponsorSegments` | has many | `(slug, item_id)` -> `playlist_items` |
| `playlist_chapter::Entity`, `playlist_segment::Entity` | `PlaylistItem` | belongs to | composite `(slug, item_id)` |

### Domain enums as columns

The enum columns use the domain types of `bakawatch-schema` directly. The schema
crate has an optional `sea-orm` feature; the store enables it, and the enums
derive `EnumIter` and `DeriveActiveEnum` under it, with `string_value` set to
the stored text. The schema crate builds without the feature and never depends
on SeaORM otherwise.

| Column(s) | Domain type | Stored values |
| --- | --- | --- |
| `rooms.creator_kind` | `OwnerKind` (`bakawatch_schema::room`) | `user`, `anonymous` |
| `rooms.default_join_role`, `room_roles.role` | `Role` | `owner`, `cohost`, `guest` |
| `accounts.site_role` | `SiteRole` (`bakawatch_schema::room::caller`) | `user`, `admin` |
| `playlist_items.source_kind` | `ItemSourceKind` (`bakawatch_schema::room`) | `remoteUrl`, `localFile` |
| `playlist_item_sponsor_segments.category` | `SponsorCategory` | `sponsor`, `selfpromo`, `interaction`, `intro`, `outro`, `preview`, `filler`, `music_offtopic` |
| `playlist_item_sponsor_segments.action_type` | `SponsorActionType` | `skip` |
| `audits.action` | `AuditAction` (`bakawatch_schema::audit`) | `admin.create`, `admin.promote`, `admin.set_role`, `admin.disable`, `admin.enable`, `room.delete` |

A value outside its set cannot be written (the enum takes no other value), and
a stored value outside it fails the row query with `DbErr::Type`. The
corrupt-row policy (skip a bad row in a listing, fail a single-room read)
covers the values decoded after the query (`SqlStoreError::Corrupt`).

The media resolution kind `SourceKind` (`native`, `direct`, `extracted`) is
not stored and has no column.

### Timestamps

Every instant column is `TimeDateTimeWithTimeZone` (sea-orm's `with-time`
type, which is `time::OffsetDateTime`; the workspace enables the feature on
sea-orm). The domain types on the other side are `time::OffsetDateTime` too
(room `created_at`, `updated_at`, `empty_since`,
`join_password_updated_at`; account and identity `created_at`; audit
`occurred_at`), so the entity conversions (`sql/entities/`, `helpers/room_rows.rs`) map
the values straight through with no conversion module.

The realtime engine reads its clock as unix milliseconds (its playback and wait
arithmetic is integer millis) and converts a reading to an instant once, at the
stamp, with `bakawatch_schema::instant::from_unix_millis`; that function is the
one boundary between the integer protocol clock and the domain instant.

Values round-trip on both backends: the migration, the room-state, and the
instant-contract tests read the entities back and compare the instants.

On Postgres the column is `timestamp with time zone` (`timestamptz`,
microsecond precision). On SQLite sqlx stores an `OffsetDateTime` as RFC 3339
text in UTC (`2023-11-14T22:13:20.123Z`), and the column's declared type is
sea-query's `timestamp_with_timezone_text`. The text keeps the millisecond
digits; the fraction is written only when it is non-zero, so the text does not
have a fixed width.

**SQLite ordering caveat.** Because of the variable width, text order is exact
only between different seconds. `...:10Z` sorts after `...:10.2Z`. Two places depend
on this:

* The sweep filter `empty_since <= cutoff` runs as a prefilter on the
  indexed column with the bound widened by one second; a bound one second
  past the cutoff lies in a later second than any due value, so the text order
  drops no due row. The exact millisecond check in Rust decides
  (`sweep_candidates`). The sweep test covers a whole second against a
  fractional one at the boundary.
* `ORDER BY` on `identities.created_at` is exact because those values are
  whole seconds.

Both backends use `idx_rooms_empty_since` for the sweep prefilter.

## The JSON column: `rooms.sponsor_block`

`rooms.sponsor_block` is `Option<SponsorBlockJson>`
(`sql/entities/sponsor_block.rs`), a serde-transparent wrapper around
`SponsorBlockSettings` deriving `FromJsonQueryResult`. The column type is
`JsonBinary` in the entity and in the migration: `jsonb` on Postgres,
`jsonb_text` (TEXT affinity) on SQLite, where it stores the JSON text and
`json_valid` reads it back. SeaORM binds a `Value::Json` on write and decodes it
with sqlx's JSON codec on read; no call site serializes the settings by hand.

The audit entry is not a JSON column: `audits.entry` was a JSON string that
the code wrote, and the migration above replaces it with typed columns.

## Foreign keys and indices: what and why

| Object | Kind | Serves | Decision |
| --- | --- | --- | --- |
| `identities.uid` → `accounts.uid` | FK, `ON DELETE CASCADE` | Integrity: an identity without an account can never sign in. Account deletion is one `DELETE` on `accounts`; the cascade removes the links | Added |
| `room_roles.slug` → `rooms.slug` | FK, `ON UPDATE CASCADE`, `ON DELETE CASCADE` | Every child row follows a rename and disappears with its room | Added |
| `playlist_items.slug` → `rooms.slug` | FK, same actions | Same | Added |
| `playlist_item_chapters`, `playlist_item_sponsor_segments` → `playlist_items(slug, item_id)` | FK, same actions | Chapter and segment rows follow their item | Added |
| `rooms.creator_id` → `accounts.uid` | none | The creator can be a browser id (anonymous), which no account row carries | Deliberately not added |
| `room_roles (user_id, role)` | primary key `(slug, user_id)` | Owner listing `WHERE user_id = ? AND role = 'owner'` (`list_owned_rooms`, account deletion guard) | Existing key; `idx_rooms_owner` dropped by migration 7 |
| `idx_rooms_empty_since (empty_since)` | index | Sweep candidates, prefiltered on the indexed column (see the SQLite caveat above) | Kept; rebuilt on the timestamp column by migration 4, followed the rename in migration 5 |
| `idx_identities_uid (uid)` | index | Identities per account (`load_identities`, `load_identity_links`, unlink) | Already present, kept |
| `idx_playlist_items_position (slug, position)` | index | Loading a room's items in queue order (`ORDER BY position` for one slug or a batch) | Added |
| `(slug, item_id)` / `(slug, item_id, ord)` primary keys | index (implicit) | Child lookups by item and the FK check; the prefix serves `WHERE slug IN (...)` loads too | Implicit, by the key choice |
| `room_roles (slug, user_id)` primary key | index (implicit) | Role loads by room; no query reads by `user_id` alone | No separate `user_id` index: no query needs one |
| `accounts.created_at`, `audits.occurred_at` | none | No filter on them; the audit order is the id | Not indexed |

Postgres does not index a foreign key's referencing columns automatically;
here the child keys lead with `(slug)` or `(slug, item_id)`, so the primary
keys serve the FK checks on both backends.

## Unique-violation detection

```rust
pub(crate) fn is_unique_violation(err: &sea_orm::DbErr) -> bool
```

Matches the message text: `"UNIQUE constraint failed"` (SQLite) or
`"duplicate key"` (Postgres). It turns a lost claim race (slug taken, name
taken, uid collision) into an outcome by re-reading.

## Transactions (`sql/mod.rs`)

`SqlStore::begin_write` opens every durable write transaction. On SQLite it is
`BEGIN IMMEDIATE` (`TransactionOptions { sqlite_transaction_mode: Immediate }`),
so the write lock is taken at `BEGIN` and a concurrent writer waits rather than
failing an upgrade mid-transaction. On Postgres it is the plain `BEGIN`.

## Audit log (`sql/helpers/audit_log.rs`)

`SqlStore::append_audit(entry: &AuditEntry)` inserts one row (the actor, the action,
the target, and `occurred_at` as the entry's instant) and then trims to the newest
10 000 rows (`crate::repos::admin::AUDIT_ADMIN_MAX_ENTRIES`) with
`DELETE FROM audits WHERE id NOT IN (SELECT id FROM audits ORDER BY id DESC LIMIT 10000)`.
The cap is enforced after the insert, so the table can briefly hold one row
more than the cap. `list_audit(offset, limit)` selects oldest first and returns
`AuditEntry` values. The trim is checked on both backends in
`sql/trim.rs` with a bulk insert past the cap.

## ER diagram

```mermaid
erDiagram
  accounts ||--o{ identities : "uid, cascades on delete"
  rooms ||--o{ room_roles : "slug, cascades on update and delete"
  rooms ||--o{ playlist_items : "slug, cascades on update and delete"
  playlist_items ||--o{ playlist_item_chapters : "slug and item_id, cascades"
  playlist_items ||--o{ playlist_item_sponsor_segments : "slug and item_id, cascades"
  accounts {
    string uid PK
    string username
    string username_lower UK
    string display_name
    string password_hash
    string site_role
    boolean disabled
    timestamp created_at
  }
  identities {
    string provider PK
    string subject PK
    string uid FK
    timestamp created_at
  }
  rooms {
    string slug PK
    string creator_id
    string creator_kind
    jsonb sponsor_block
    boolean permanent
    timestamp empty_since
    boolean join_password_enabled
    string join_password_hash
    bigint admission_version
    string default_join_role
    string instance_id
    bigint revision
    timestamp created_at
    timestamp updated_at
  }
  room_roles {
    string slug PK
    string user_id PK
    string role
  }
  playlist_items {
    string slug PK
    string item_id PK
    bigint position
    string name
    string source_kind
    string source_url
    double duration_seconds
    string local_media_id
  }
  playlist_item_chapters {
    string slug PK
    string item_id PK
    bigint ord PK
    bigint start_ms
    bigint end_ms
    string title
  }
  playlist_item_sponsor_segments {
    string slug PK
    string item_id PK
    bigint ord PK
    bigint start_ms
    bigint end_ms
    string category
    string action_type
  }
  audits {
    bigint id PK
    string actor
    string action
    string target
    timestamp occurred_at
  }
```

`rooms.creator_id` has no edge to `accounts`: it can name an anonymous browser id,
which no account row carries.
