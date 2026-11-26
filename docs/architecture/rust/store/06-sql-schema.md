# SQL backend: connection, entities, migrations, schema

Files: `crates/store/src/sql/mod.rs`,
`crates/store/src/sql/entities/{mod,account,identity,room,room_role,playlist_item,playlist_chapter,playlist_segment,audit,enums,sponsor_block,timestamps}.rs`,
`crates/store/src/sql/migration/{mod,m20261119_000001_init,m20261120_000001_account_display_name,m20261126_000001_room_columns}.rs`,
`crates/store/src/sql/{room_load,room_rows,room_write,rooms,txn,audit_log}.rs`.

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
| `connect_sql_only` | `async fn connect_sql_only(database_url: &str) -> Result<Self, SqlStoreError>` | Same without Valkey; tests only. Valkey-backed reads then read every room with no live half |
| `db` | `fn db(&self) -> &DatabaseConnection` | Raw handle for migration and schema tests |
| `load_durable(condition)` / `load_durable_room(slug)` | `pub(crate)` | Batched durable loads (see [05-room-record.md](05-room-record.md)) |
| `insert_durable`, `commit_durable`, `delete_durable` | `pub(crate)` | One write transaction each (`begin_write`) |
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
applies `steps` migrations (all when `None`). The migration tests seed a
database at an earlier schema with `Some(2)` and finish with `None`.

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
| 3 | `m20261126_000001_room_columns` | Dissolves `rooms.state_json` (see below). Runs in one transaction on both backends (`use_transaction() -> Some(true)`), so a failure leaves the schema as it was. |

Migration 3, step by step:

1. `ALTER TABLE rooms ADD COLUMN` for each new scalar, one statement per column
   (SQLite accepts one `ADD COLUMN` per `ALTER`): `creator_id`, `creator_kind`,
   `owner_updated_at`, `youtube_iframe`, `sponsor_block` (native JSON),
   `join_password_enabled`, `join_password_updated_at`, `join_password_hash`,
   `join_password_salt`, `admission_version`, `default_join_role`,
   `structural_revision`. Each new `NOT NULL` column has a default.
2. Creates `room_roles`, `playlist_items` (with `idx_playlist_items_position`),
   `playlist_item_chapters`, and `playlist_item_sponsor_segments`, each with its
   foreign key.
3. Converts every `rooms.state_json` row (`convert_rooms`). The record is parsed
   with **frozen** serde structs in the migration file (`OldRoom`, `OldItem`, and
   their parts), which describe the JSON the previous code wrote. They are not
   the live schema types, so a later change to those cannot change what this
   migration reads. The SponsorBlock settings are copied as one JSON value
   (`SqlValue::Json`), not re-serialized text.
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

Nothing is written to Valkey by the migration. Every remote item reads as
`resolving` and resolves again on its first play. A `local_file` item reads as
`resolving` until its provider publishes `local-media:ready` again.

The migration is the only place the old JSON shape is read; a rollback is not
provided (`down` is the SeaORM default error).

## Tables

All column types are portable: `string` (TEXT), `text`, `boolean`,
`big_integer`, `double`, native JSON, and an autoincrement big-integer audit
key. Timestamps are unix millis except account and identity `created_at`
(unix seconds as TEXT). The one JSON column is `rooms.sponsor_block`.

## Entities: relations and typed columns

`crates/store/src/sql/entities/` declares one entity per table. Every entity's
`Relation` enum and `Related` impls mirror the foreign keys above, and the
relation loaders use them (see
[05-room-record.md](05-room-record.md)):

| Entity | Relation | Kind | Key |
| --- | --- | --- | --- |
| `account::Entity` | `Identities` | has many | `identities.uid` -> `accounts.uid` |
| `identity::Entity` | `Account` | belongs to | `identities.uid` -> `accounts.uid` |
| `room::Entity` | `RoomRoles`, `PlaylistItems` | has many | `slug` -> `rooms.slug` |
| `room_role::Entity` | `Room` | belongs to | `slug` -> `rooms.slug` |
| `playlist_item::Entity` | `Room` | belongs to | `slug` -> `rooms.slug` |
| `playlist_item::Entity` | `Chapters`, `SponsorSegments` | has many | `(slug, item_id)` -> `playlist_items` |
| `playlist_chapter::Entity`, `playlist_segment::Entity` | `PlaylistItem` | belongs to | composite `(slug, item_id)` |

Fixed-set text columns are `DeriveActiveEnum` types with explicit
`string_value` text, so the stored text is unchanged. The domain types in
`bakawatch-schema` never depend on SeaORM; the conversions live next to the
enums in `sql/entities/enums.rs`.

| Column(s) | Entity type | Stored values |
| --- | --- | --- |
| `rooms.owner_kind`, `rooms.creator_kind` | `OwnerKindDb` | `user`, `anonymous` |
| `rooms.default_join_role`, `room_roles.role` | `RoleDb` | `owner`, `moderator`, `guest` |
| `accounts.site_role` | `SiteRoleDb` | `user`, `admin` |
| `playlist_items.source_kind` | `SourceKindDb` | `remote_url`, `local_file` |
| `playlist_item_sponsor_segments.category` | `SponsorCategoryDb` | `sponsor`, `selfpromo`, `interaction`, `intro`, `outro`, `preview`, `filler`, `music_offtopic` |
| `playlist_item_sponsor_segments.action_type` | `SponsorActionDb` | `skip` |

An out-of-set value cannot be produced by this code (writers convert the domain
value and refuse anything else); if one is stored by hand or by a downgrade, the
row query fails with a `DbErr::Type` instead of decoding. The corrupt-row
policy (skip a bad row in a listing, fail a single-room read) still covers the
values decoded after the query (`SqlStoreError::Corrupt`).

Timestamp columns are wrappers from `sql/entities/timestamps.rs`, mapped with
`DeriveValueType` so the database sees the same integer or text:

| Column(s) | Entity type | Stored form |
| --- | --- | --- |
| `rooms.owner_updated_at`, `created_at`, `updated_at` | `UnixMillis` | BIGINT unix millis |
| `rooms.empty_since_ms`, `join_password_updated_at` | `Option<UnixMillis>` | nullable BIGINT unix millis |
| `accounts.created_at`, `identities.created_at` | `UnixSeconds` | TEXT unix seconds (decimal string) |

`rooms.sponsor_block` is `Option<SponsorBlockJson>`
(`sql/entities/sponsor_block.rs`), a serde-transparent wrapper around
`SponsorBlockSettings` deriving `FromJsonQueryResult`. The column type is
`JsonBinary` in the entity and in the migration: `jsonb` on Postgres,
`jsonb_text` (TEXT affinity) on SQLite, where it stores the JSON text and
`json_valid` reads it back. SeaORM binds a `Value::Json` on write and decodes it
with sqlx's JSON codec on read; no call site serializes the settings by hand.

### `accounts` (`sql/entities/account.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `uid` | TEXT | primary key |
| `username` | TEXT | not null; display case preserved |
| `username_lower` | TEXT | not null; unique index `idx_accounts_username_lower` |
| `display_name` | TEXT | nullable |
| `password_hash` | TEXT | not null; argon2id PHC, empty for OIDC-only rows |
| `site_role` | TEXT | not null; `user` or `admin` |
| `disabled` | BOOLEAN | not null |
| `created_at` | TEXT | not null; unix seconds as text (`UnixSeconds`) |

### `identities` (`sql/entities/identity.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `provider` | TEXT | composite primary key (`provider`, `subject`) |
| `subject` | TEXT | composite primary key |
| `uid` | TEXT | not null; foreign key to `accounts(uid)` `ON DELETE CASCADE`; index `idx_identities_uid` |
| `created_at` | TEXT | not null; the link time, unix seconds as text (`UnixSeconds`; shown in the admin user list) |

### `rooms` (`sql/entities/room.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `slug` | TEXT | primary key; referenced by the child tables with `ON UPDATE CASCADE`, `ON DELETE CASCADE` |
| `owner_id` | TEXT | not null; index `idx_rooms_owner` with `owner_kind` |
| `owner_kind` | TEXT | not null; `user` or `anonymous` |
| `owner_updated_at` | BIGINT | not null; last ownership change (`UnixMillis`) |
| `creator_id` | TEXT | not null (stable across ownership transfers) |
| `creator_kind` | TEXT | not null; `user` or `anonymous` |
| `youtube_iframe` | BOOLEAN | nullable (`NULL` falls back to the server default) |
| `sponsor_block` | JSONB (`jsonb`) on Postgres; `jsonb_text` (TEXT affinity) on SQLite | nullable; `SponsorBlockSettings` JSON, `NULL` means defaults |
| `display_name` | TEXT | nullable |
| `permanent` | BOOLEAN | not null |
| `empty_since_ms` | BIGINT | nullable; `UnixMillis`; index `idx_rooms_empty_since` (the sweep filter) |
| `join_password_enabled` | BOOLEAN | not null |
| `join_password_updated_at` | BIGINT | nullable; `UnixMillis` |
| `join_password_hash` | TEXT | nullable; PHC argon2id, server-side only |
| `join_password_salt` | TEXT | nullable; server-side only |
| `admission_version` | BIGINT | not null |
| `default_join_role` | TEXT | not null; `owner`, `moderator`, or `guest` |
| `structural_revision` | BIGINT | not null |
| `revision` | BIGINT | not null, default `0`; durable CAS fence |
| `created_at` | BIGINT | not null; unix millis of creation (`UnixMillis`) |
| `updated_at` | BIGINT | not null; unix millis of the last durable write (`UnixMillis`) |

### `room_roles` (`sql/entities/room_role.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `slug` | TEXT | primary key (part); foreign key to `rooms(slug)` cascading on update and delete |
| `user_id` | TEXT | primary key (part) |
| `role` | TEXT | not null; `owner`, `moderator`, or `guest` |

### `playlist_items` (`sql/entities/playlist_item.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `slug` | TEXT | primary key (part); foreign key to `rooms(slug)` cascading |
| `item_id` | TEXT | primary key (part) |
| `position` | BIGINT | not null; queue index, index `idx_playlist_items_position (slug, position)` |
| `name`, `source_url` | TEXT | not null |
| `source_kind` | TEXT | not null; `SourceKindDb` (`remote_url` or `local_file`) |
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
| `category` (segments) | TEXT | not null; `SponsorCategoryDb` |
| `action_type` (segments) | TEXT | not null; `SponsorActionDb` (`skip`) |

### `audits` (`sql/entities/audit.rs`)

| Column | Type | Constraints |
| --- | --- | --- |
| `id` | BIGINT | primary key, autoincrement; append order |
| `entry` | TEXT | not null; opaque JSON (stays TEXT: the init migration has run on deployed databases; a later migration can move it to native JSON) |

`seaql_migrations` is SeaORM's bookkeeping table.

## Foreign keys and indices: what and why

| Object | Kind | Serves | Decision |
| --- | --- | --- | --- |
| `identities.uid` → `accounts.uid` | FK, `ON DELETE CASCADE` | Integrity: an identity without an account can never sign in. Account deletion is one `DELETE` on `accounts`; the cascade removes the links | Added |
| `room_roles.slug` → `rooms.slug` | FK, `ON UPDATE CASCADE`, `ON DELETE CASCADE` | Every child row follows a rename and disappears with its room | Added |
| `playlist_items.slug` → `rooms.slug` | FK, same actions | Same | Added |
| `playlist_item_chapters`, `playlist_item_sponsor_segments` → `playlist_items(slug, item_id)` | FK, same actions | Chapter and segment rows follow their item | Added |
| `rooms.owner_id` → `accounts.uid` | none | Owner is an account for `owner_kind = user` but a browser id for `anonymous` (the FK would refuse every anonymous room). The "owned rooms block account deletion" rule stays in code (`list_owned_rooms` in the delete path) | Deliberately not added |
| `rooms.creator_id` → `accounts.uid` | none | Same reason as `owner_id` | Deliberately not added |
| `idx_rooms_owner (owner_id, owner_kind)` | index | Owner listing `WHERE owner_id = ? AND owner_kind = 'user'` (`list_owned_rooms`, account deletion guard). Replaces the single-column index | Added (replaces `idx_rooms_owner`) |
| `idx_rooms_empty_since (empty_since_ms)` | index | Sweep candidates `WHERE empty_since_ms IS NOT NULL AND empty_since_ms <= ?` | Already present, kept |
| `idx_identities_uid (uid)` | index | Identities per account (`load_identities`, `load_identity_links`, unlink) | Already present, kept |
| `idx_playlist_items_position (slug, position)` | index | Loading a room's items in queue order (`ORDER BY position` for one slug or a batch) | Added |
| `(slug, item_id)` / `(slug, item_id, ord)` primary keys | index (implicit) | Child lookups by item and the FK check; the prefix serves `WHERE slug IN (...)` loads too | Implicit, by the key choice |
| `room_roles (slug, user_id)` primary key | index (implicit) | Role loads by room; no query reads by `user_id` alone | No separate `user_id` index: no query needs one |
| `accounts.created_at`, `audits` | none | No filter or ordering on them besides the audit id order | Not added |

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

## Transactions (`sql/txn.rs`)

`begin_write(db)` opens every durable write transaction. On SQLite it is
`BEGIN IMMEDIATE` (`TransactionOptions { sqlite_transaction_mode: Immediate }`),
so the write lock is taken at `BEGIN` and a concurrent writer waits rather than
failing an upgrade mid-transaction. On Postgres it is the plain `BEGIN`.

## Audit log (`sql/audit_log.rs`)

`append_entry` inserts one row and then trims to the newest 10 000 rows
(`crate::cli_admin::AUDIT_ADMIN_MAX_ENTRIES`) with
`DELETE FROM audits WHERE id NOT IN (SELECT id FROM audits ORDER BY id DESC LIMIT 10000)`.
The cap is enforced after the insert, so the table can briefly hold one row
more than the cap. `list_audit(offset, limit)` selects oldest first.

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
    string created_at
  }
  identities {
    string provider PK
    string subject PK
    string uid FK
    string created_at
  }
  rooms {
    string slug PK
    string owner_id
    string owner_kind
    bigint owner_updated_at
    string creator_id
    string creator_kind
    jsonb sponsor_block
    boolean permanent
    bigint empty_since_ms
    boolean join_password_enabled
    string join_password_hash
    bigint admission_version
    string default_join_role
    bigint structural_revision
    bigint revision
    bigint created_at
    bigint updated_at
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
    string entry
  }
```

`rooms.owner_id` and `creator_id` have no edge to `accounts`: they can name an
anonymous browser id, which no account row carries.
