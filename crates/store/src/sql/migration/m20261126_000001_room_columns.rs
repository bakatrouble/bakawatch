//! Room state dissolved into columns and tables.
//!
//! * `rooms` gains the durable scalars as columns (creator, owner timestamp,
//!   join-password record, admission and role settings, and the room instance
//!   id). Every converted row gets its own fresh instance id.
//!   The owner and join-password timestamps are `timestamp with time zone`
//!   columns. The SponsorBlock settings become one native JSON column
//!   (`jsonb` on Postgres; a text-affinity JSON column on SQLite), holding the
//!   same object the record carried.
//! * Roles, playlist items, chapters, and sponsor segments move to their own
//!   tables, keyed by the room slug (and item id), with foreign keys that
//!   cascade on delete and on slug rename.
//! * Every existing `rooms.state_json` row is converted. The record is parsed
//!   with the frozen structs below, which describe the JSON as it was
//!   written before this migration. They are not the live schema types, so a
//!   later change to those types cannot change what this migration reads.
//! * Resolver output (ingest status and error, playback plan, streams,
//!   tracks, liveness, the playable URL) is not carried over: it lives in
//!   Valkey now. Every remote item reads as `resolving` and resolves again on
//!   its first play. A local file reads as `resolving` until its provider
//!   publishes `local-media:ready` again. Nothing is written to Valkey here.
//! * `identities.uid` gets a foreign key to `accounts.uid`. SQLite cannot add
//!   a foreign key to an existing table, so the table is rebuilt; identities
//!   without an account (unusable for sign-in) are dropped first.
//! * `rooms.state_json` is dropped last.
//!
//! The migration runs in a transaction on both backends, so a failure leaves
//! the schema as it was and the next start retries it whole.

use std::collections::BTreeMap;

use sea_orm::{QueryResult, Value as SqlValue};
use sea_orm_migration::prelude::*;
use sea_query::{Expr, ForeignKeyAction, Query};
use serde::Deserialize;
use serde_json::Value as Json;
use time::OffsetDateTime;

pub(super) struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &'static str {
        "m20261126_000001_room_columns"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        add_room_columns(manager).await?;
        create_child_tables(manager).await?;
        convert_rooms(manager).await?;
        replace_owner_index(manager).await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Rooms::Table)
                    .drop_column(Rooms::StateJson)
                    .to_owned(),
            )
            .await?;
        rebuild_identities(manager).await
    }
}

// The identifiers this migration uses, one enum per table.

#[derive(DeriveIden)]
enum Rooms {
    Table,
    Slug,
    InstanceId,
    OwnerId,
    OwnerKind,
    OwnerUpdatedAt,
    CreatorId,
    CreatorKind,
    YoutubeIframe,
    SponsorBlock,
    DisplayName,
    Permanent,
    JoinPasswordEnabled,
    JoinPasswordUpdatedAt,
    JoinPasswordHash,
    JoinPasswordSalt,
    AdmissionVersion,
    DefaultJoinRole,
    UpdatedAt,
    StateJson,
}

#[derive(DeriveIden)]
enum RoomRoles {
    Table,
    Slug,
    UserId,
    Role,
}

#[derive(DeriveIden)]
enum PlaylistItems {
    Table,
    Slug,
    ItemId,
    Position,
    Name,
    SourceKind,
    SourceUrl,
    DurationSeconds,
    DurationMs,
    ThumbnailUrl,
    Author,
    ImportedFromPlaylistId,
    LocalMediaId,
    LocalMimeType,
    LocalSizeBytes,
    LocalOriginUserId,
}

#[derive(DeriveIden)]
enum PlaylistItemChapters {
    Table,
    Slug,
    ItemId,
    Ord,
    StartMs,
    EndMs,
    Title,
}

#[derive(DeriveIden)]
enum PlaylistItemSponsorSegments {
    Table,
    Slug,
    ItemId,
    Ord,
    StartMs,
    EndMs,
    Category,
    ActionType,
}

#[derive(DeriveIden)]
enum Accounts {
    Table,
    Uid,
}

#[derive(DeriveIden)]
enum Identities {
    Table,
    Provider,
    Subject,
    Uid,
    CreatedAt,
}

#[derive(DeriveIden)]
enum IdentitiesRebuilt {
    Table,
}

// DDL on `rooms`: the scalar columns and the owner index.

/// One `ADD COLUMN` per statement (SQLite accepts only one per ALTER).
async fn add_room_columns(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    let columns = vec![
        ColumnDef::new(Rooms::CreatorId)
            .string()
            .not_null()
            .default("")
            .to_owned(),
        ColumnDef::new(Rooms::CreatorKind)
            .string()
            .not_null()
            .default("user")
            .to_owned(),
        ColumnDef::new(Rooms::OwnerUpdatedAt)
            .timestamp_with_time_zone()
            .not_null()
            .default("1970-01-01T00:00:00Z")
            .to_owned(),
        ColumnDef::new(Rooms::YoutubeIframe).boolean().to_owned(),
        ColumnDef::new(Rooms::SponsorBlock).json_binary().to_owned(),
        ColumnDef::new(Rooms::JoinPasswordEnabled)
            .boolean()
            .not_null()
            .default(false)
            .to_owned(),
        ColumnDef::new(Rooms::JoinPasswordUpdatedAt)
            .timestamp_with_time_zone()
            .to_owned(),
        ColumnDef::new(Rooms::JoinPasswordHash).string().to_owned(),
        ColumnDef::new(Rooms::JoinPasswordSalt).string().to_owned(),
        ColumnDef::new(Rooms::AdmissionVersion)
            .big_integer()
            .not_null()
            .default(1)
            .to_owned(),
        ColumnDef::new(Rooms::DefaultJoinRole)
            .string()
            .not_null()
            .default("guest")
            .to_owned(),
        ColumnDef::new(Rooms::InstanceId)
            .string()
            .not_null()
            .default("")
            .to_owned(),
    ];
    for column in columns {
        manager
            .alter_table(
                Table::alter()
                    .table(Rooms::Table)
                    .add_column(column)
                    .to_owned(),
            )
            .await?;
    }
    Ok(())
}

/// The owner index covers the owner listing filter (`owner_id`, `owner_kind`).
async fn replace_owner_index(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .drop_index(
            Index::drop()
                .table(Rooms::Table)
                .name("idx_rooms_owner")
                .to_owned(),
        )
        .await?;
    manager
        .create_index(
            Index::create()
                .table(Rooms::Table)
                .col(Rooms::OwnerId)
                .col(Rooms::OwnerKind)
                .name("idx_rooms_owner")
                .to_owned(),
        )
        .await
}

// DDL on the child tables: room roles, playlist items, chapters, segments.

/// The four child tables. Each references its parent with `ON UPDATE
/// CASCADE` (a slug rename moves the children) and `ON DELETE CASCADE`.
async fn create_child_tables(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    create_room_roles(manager).await?;
    create_playlist_items(manager).await?;
    create_item_chapters(manager).await?;
    create_item_segments(manager).await
}

/// The `room_roles` table: one row per participant role, cascading with its room.
async fn create_room_roles(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(RoomRoles::Table)
                .col(ColumnDef::new(RoomRoles::Slug).string().not_null())
                .col(ColumnDef::new(RoomRoles::UserId).string().not_null())
                .col(ColumnDef::new(RoomRoles::Role).string().not_null())
                .primary_key(Index::create().col(RoomRoles::Slug).col(RoomRoles::UserId))
                .foreign_key(
                    ForeignKey::create()
                        .from(RoomRoles::Table, RoomRoles::Slug)
                        .to(Rooms::Table, Rooms::Slug)
                        .on_update(ForeignKeyAction::Cascade)
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
    Ok(())
}

/// The `playlist_items` table and its queue-position index.
async fn create_playlist_items(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(PlaylistItems::Table)
                .col(ColumnDef::new(PlaylistItems::Slug).string().not_null())
                .col(ColumnDef::new(PlaylistItems::ItemId).string().not_null())
                .col(
                    ColumnDef::new(PlaylistItems::Position)
                        .big_integer()
                        .not_null(),
                )
                .col(ColumnDef::new(PlaylistItems::Name).string().not_null())
                .col(
                    ColumnDef::new(PlaylistItems::SourceKind)
                        .string()
                        .not_null(),
                )
                .col(ColumnDef::new(PlaylistItems::SourceUrl).string().not_null())
                .col(ColumnDef::new(PlaylistItems::DurationSeconds).double())
                .col(ColumnDef::new(PlaylistItems::DurationMs).double())
                .col(ColumnDef::new(PlaylistItems::ThumbnailUrl).string())
                .col(ColumnDef::new(PlaylistItems::Author).string())
                .col(ColumnDef::new(PlaylistItems::ImportedFromPlaylistId).string())
                .col(ColumnDef::new(PlaylistItems::LocalMediaId).string())
                .col(ColumnDef::new(PlaylistItems::LocalMimeType).string())
                .col(ColumnDef::new(PlaylistItems::LocalSizeBytes).big_integer())
                .col(ColumnDef::new(PlaylistItems::LocalOriginUserId).string())
                .primary_key(
                    Index::create()
                        .col(PlaylistItems::Slug)
                        .col(PlaylistItems::ItemId),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(PlaylistItems::Table, PlaylistItems::Slug)
                        .to(Rooms::Table, Rooms::Slug)
                        .on_update(ForeignKeyAction::Cascade)
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
    manager
        .create_index(
            Index::create()
                .table(PlaylistItems::Table)
                .col(PlaylistItems::Slug)
                .col(PlaylistItems::Position)
                .name("idx_playlist_items_position")
                .to_owned(),
        )
        .await?;
    Ok(())
}

/// The `playlist_item_chapters` table, cascading with its item.
async fn create_item_chapters(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(PlaylistItemChapters::Table)
                .col(
                    ColumnDef::new(PlaylistItemChapters::Slug)
                        .string()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemChapters::ItemId)
                        .string()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemChapters::Ord)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemChapters::StartMs)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemChapters::EndMs)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemChapters::Title)
                        .text()
                        .not_null(),
                )
                .primary_key(
                    Index::create()
                        .col(PlaylistItemChapters::Slug)
                        .col(PlaylistItemChapters::ItemId)
                        .col(PlaylistItemChapters::Ord),
                )
                .foreign_key(&mut item_foreign_key(
                    PlaylistItemChapters::Table,
                    PlaylistItemChapters::Slug,
                    PlaylistItemChapters::ItemId,
                ))
                .to_owned(),
        )
        .await?;
    Ok(())
}

/// The `playlist_item_sponsor_segments` table, cascading with its item.
async fn create_item_segments(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(PlaylistItemSponsorSegments::Table)
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::Slug)
                        .string()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::ItemId)
                        .string()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::Ord)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::StartMs)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::EndMs)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::Category)
                        .string()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::ActionType)
                        .string()
                        .not_null(),
                )
                .primary_key(
                    Index::create()
                        .col(PlaylistItemSponsorSegments::Slug)
                        .col(PlaylistItemSponsorSegments::ItemId)
                        .col(PlaylistItemSponsorSegments::Ord),
                )
                .foreign_key(&mut item_foreign_key(
                    PlaylistItemSponsorSegments::Table,
                    PlaylistItemSponsorSegments::Slug,
                    PlaylistItemSponsorSegments::ItemId,
                ))
                .to_owned(),
        )
        .await
}

/// Foreign key from an item's child table `(slug, item_id)` to
/// `playlist_items(slug, item_id)`.
fn item_foreign_key(
    child: impl Iden + 'static,
    slug: impl Iden + 'static,
    item_id: impl Iden + 'static,
) -> ForeignKeyCreateStatement {
    ForeignKey::create()
        .from_tbl(child)
        .from_col(slug)
        .from_col(item_id)
        .to_tbl(PlaylistItems::Table)
        .to_col(PlaylistItems::Slug)
        .to_col(PlaylistItems::ItemId)
        .on_update(ForeignKeyAction::Cascade)
        .on_delete(ForeignKeyAction::Cascade)
        .to_owned()
}

// Row conversion for the room-columns migration: every `rooms.state_json`
// row becomes its columns and its child rows. The record is parsed with the
// frozen structs below (the JSON as it was written before the migration),
// never with the live schema types.

/// Frozen: the record JSON of `rooms.state_json` before this migration.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldRoom {
    owner_id: String,
    owner_kind: OldKind,
    owner_updated_at: i64,
    creator: OldCreator,
    #[serde(default)]
    youtube_iframe: Option<bool>,
    /// SponsorBlock settings: stored as the JSON value of the native JSON
    /// column.
    #[serde(default)]
    sponsor_block: Option<Json>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    permanent: bool,
    #[serde(default)]
    playlist: Vec<OldItem>,
    #[serde(default)]
    roles: BTreeMap<String, OldRole>,
    room_security: OldSecurity,
    updated_at: i64,
}

/// Frozen: an owner or creator kind.
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum OldKind {
    User,
    Anonymous,
}

/// Frozen: a participant role.
#[derive(Deserialize, Clone, Copy, Default)]
#[serde(rename_all = "lowercase")]
enum OldRole {
    Owner,
    Moderator,
    #[default]
    Guest,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldCreator {
    id: String,
    kind: OldKind,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldSecurity {
    #[serde(default)]
    join_password_enabled: bool,
    #[serde(default)]
    join_password_updated_at: Option<i64>,
    admission_version: u64,
    default_join_role: OldRole,
    #[serde(default)]
    join_password_hash: Option<String>,
    #[serde(default)]
    join_password_salt: Option<String>,
}

/// Frozen: one playlist item. Its durable fields were either named fields or
/// `extra` keys; the resolver keys in `extra` (ingest, streams, tracks,
/// liveness, the bare `error`) are dropped on purpose.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldItem {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    source_kind: String,
    #[serde(default)]
    source_url: String,
    #[serde(default)]
    chapters: Vec<OldChapter>,
    #[serde(default)]
    sponsor_segments: Vec<OldSegment>,
    #[serde(flatten)]
    extra: serde_json::Map<String, Json>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldChapter {
    start_ms: u64,
    end_ms: u64,
    #[serde(default)]
    title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldSegment {
    start_ms: u64,
    end_ms: u64,
    category: String,
    action_type: String,
}

/// Convert every `rooms.state_json` row into its columns and child rows.
async fn convert_rooms(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    let db = manager.get_connection();
    let select = Query::select()
        .columns([Rooms::Slug, Rooms::StateJson])
        .from(Rooms::Table)
        .to_owned();
    let rows = db.query_all(&select).await?;
    for row in rows {
        convert_row(manager, &row).await?;
    }
    Ok(())
}

async fn convert_row(manager: &SchemaManager<'_>, row: &QueryResult) -> Result<(), DbErr> {
    let slug: String = row.try_get("", "slug")?;
    let raw: String = row.try_get("", "state_json")?;
    let record: OldRoom = serde_json::from_str(&raw)
        .map_err(|err| DbErr::Migration(format!("room {slug:?}: state_json: {err}")))?;
    // The settings were one JSON value in the record; the column holds the
    // same value as native JSON now (jsonb on Postgres, text-affinity JSON
    // on SQLite).
    let sponsor_block = record.sponsor_block.clone().map(Box::new);
    let update = Query::update()
        .table(Rooms::Table)
        .values([
            (
                Rooms::InstanceId,
                SqlValue::from(uuid::Uuid::new_v4().to_string()).into(),
            ),
            (
                Rooms::OwnerId,
                SqlValue::from(record.owner_id.clone()).into(),
            ),
            (Rooms::OwnerKind, kind_text(record.owner_kind).into()),
            (
                Rooms::OwnerUpdatedAt,
                at_millis(record.owner_updated_at)?.into(),
            ),
            (
                Rooms::CreatorId,
                SqlValue::from(record.creator.id.clone()).into(),
            ),
            (Rooms::CreatorKind, kind_text(record.creator.kind).into()),
            (
                Rooms::YoutubeIframe,
                SqlValue::from(record.youtube_iframe).into(),
            ),
            (Rooms::SponsorBlock, SqlValue::Json(sponsor_block).into()),
            (
                Rooms::DisplayName,
                SqlValue::from(record.display_name.clone()).into(),
            ),
            (Rooms::Permanent, SqlValue::from(record.permanent).into()),
            (
                Rooms::JoinPasswordEnabled,
                SqlValue::from(record.room_security.join_password_enabled).into(),
            ),
            (
                Rooms::JoinPasswordUpdatedAt,
                optional_at_millis(record.room_security.join_password_updated_at)?.into(),
            ),
            (
                Rooms::JoinPasswordHash,
                SqlValue::from(record.room_security.join_password_hash.clone()).into(),
            ),
            (
                Rooms::JoinPasswordSalt,
                SqlValue::from(record.room_security.join_password_salt.clone()).into(),
            ),
            (
                Rooms::AdmissionVersion,
                SqlValue::from(to_i64(record.room_security.admission_version)).into(),
            ),
            (
                Rooms::DefaultJoinRole,
                role_text(record.room_security.default_join_role).into(),
            ),
            (Rooms::UpdatedAt, SqlValue::from(record.updated_at).into()),
        ])
        .and_where(Expr::col(Rooms::Slug).eq(slug.clone()))
        .to_owned();
    let db = manager.get_connection();
    db.execute(&update).await?;
    for (user, role) in &record.roles {
        let insert = Query::insert()
            .into_table(RoomRoles::Table)
            .columns([RoomRoles::Slug, RoomRoles::UserId, RoomRoles::Role])
            .values_panic([
                slug.clone().into(),
                user.clone().into(),
                role_text(*role).into(),
            ])
            .to_owned();
        db.execute(&insert).await?;
    }
    for (position, item) in record.playlist.iter().enumerate() {
        insert_item(manager, &slug, position, item).await?;
    }
    Ok(())
}

/// One playlist item with its chapter and segment rows.
async fn insert_item(
    manager: &SchemaManager<'_>,
    slug: &str,
    position: usize,
    item: &OldItem,
) -> Result<(), DbErr> {
    let db = manager.get_connection();
    let extra = &item.extra;
    let text = |key: &str| extra.get(key).and_then(Json::as_str).map(str::to_owned);
    let number = |key: &str| extra.get(key).and_then(Json::as_f64);
    let insert = Query::insert()
        .into_table(PlaylistItems::Table)
        .columns([
            PlaylistItems::Slug,
            PlaylistItems::ItemId,
            PlaylistItems::Position,
            PlaylistItems::Name,
            PlaylistItems::SourceKind,
            PlaylistItems::SourceUrl,
            PlaylistItems::DurationSeconds,
            PlaylistItems::DurationMs,
            PlaylistItems::ThumbnailUrl,
            PlaylistItems::Author,
            PlaylistItems::ImportedFromPlaylistId,
            PlaylistItems::LocalMediaId,
            PlaylistItems::LocalMimeType,
            PlaylistItems::LocalSizeBytes,
            PlaylistItems::LocalOriginUserId,
        ])
        .values_panic([
            slug.to_owned().into(),
            item.id.clone().into(),
            ordinal(position).into(),
            item.name.clone().into(),
            item.source_kind.clone().into(),
            item.source_url.clone().into(),
            SqlValue::from(number("durationSeconds")).into(),
            SqlValue::from(number("durationMs")).into(),
            SqlValue::from(text("thumbnailUrl")).into(),
            SqlValue::from(text("author")).into(),
            SqlValue::from(text("importedFromPlaylistId")).into(),
            SqlValue::from(text("localMediaId")).into(),
            SqlValue::from(text("localMimeType")).into(),
            SqlValue::from(
                extra
                    .get("localSizeBytes")
                    .and_then(Json::as_u64)
                    .map(to_i64),
            )
            .into(),
            SqlValue::from(text("localOriginUserId")).into(),
        ])
        .to_owned();
    db.execute(&insert).await?;
    for (ord, chapter) in item.chapters.iter().enumerate() {
        let insert = Query::insert()
            .into_table(PlaylistItemChapters::Table)
            .columns([
                PlaylistItemChapters::Slug,
                PlaylistItemChapters::ItemId,
                PlaylistItemChapters::Ord,
                PlaylistItemChapters::StartMs,
                PlaylistItemChapters::EndMs,
                PlaylistItemChapters::Title,
            ])
            .values_panic([
                slug.to_owned().into(),
                item.id.clone().into(),
                ordinal(ord).into(),
                to_i64(chapter.start_ms).into(),
                to_i64(chapter.end_ms).into(),
                chapter.title.clone().into(),
            ])
            .to_owned();
        db.execute(&insert).await?;
    }
    for (ord, segment) in item.sponsor_segments.iter().enumerate() {
        let insert = Query::insert()
            .into_table(PlaylistItemSponsorSegments::Table)
            .columns([
                PlaylistItemSponsorSegments::Slug,
                PlaylistItemSponsorSegments::ItemId,
                PlaylistItemSponsorSegments::Ord,
                PlaylistItemSponsorSegments::StartMs,
                PlaylistItemSponsorSegments::EndMs,
                PlaylistItemSponsorSegments::Category,
                PlaylistItemSponsorSegments::ActionType,
            ])
            .values_panic([
                slug.to_owned().into(),
                item.id.clone().into(),
                ordinal(ord).into(),
                to_i64(segment.start_ms).into(),
                to_i64(segment.end_ms).into(),
                segment.category.clone().into(),
                segment.action_type.clone().into(),
            ])
            .to_owned();
        db.execute(&insert).await?;
    }
    Ok(())
}

/// A frozen unix-millis value as the date-time the column holds (UTC).
fn at_millis(ms: i64) -> Result<SqlValue, DbErr> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .map(|at| SqlValue::TimeDateTimeWithTimeZone(Some(at)))
        .map_err(|err| DbErr::Migration(format!("timestamp {ms} ms: {err}")))
}

fn optional_at_millis(ms: Option<i64>) -> Result<SqlValue, DbErr> {
    match ms {
        Some(ms) => at_millis(ms),
        None => Ok(SqlValue::TimeDateTimeWithTimeZone(None)),
    }
}

fn kind_text(kind: OldKind) -> &'static str {
    match kind {
        OldKind::User => "user",
        OldKind::Anonymous => "anonymous",
    }
}

fn role_text(role: OldRole) -> &'static str {
    match role {
        OldRole::Owner => "owner",
        OldRole::Moderator => "moderator",
        OldRole::Guest => "guest",
    }
}

/// Position or ordinal of a row, as its column value.
fn ordinal(index: usize) -> i64 {
    <i64 as TryFrom<usize>>::try_from(index).unwrap_or(i64::MAX)
}

/// Unsigned frozen value to its column value (saturating, like the live code).
fn to_i64(value: u64) -> i64 {
    <i64 as TryFrom<u64>>::try_from(value).unwrap_or(i64::MAX)
}

// Rebuild of `identities` with the foreign key to `accounts`.

/// Rebuild `identities` with `uid REFERENCES accounts(uid) ON DELETE CASCADE`.
/// Rows whose account is gone are dropped with the copy.
async fn rebuild_identities(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    let known = Query::select()
        .column(Accounts::Uid)
        .from(Accounts::Table)
        .to_owned();
    let orphans = Query::delete()
        .from_table(Identities::Table)
        .and_where(Expr::col(Identities::Uid).not_in_subquery(known))
        .to_owned();
    manager.get_connection().execute(&orphans).await?;
    manager
        .create_table(
            Table::create()
                .table(IdentitiesRebuilt::Table)
                .col(ColumnDef::new(Identities::Provider).string().not_null())
                .col(ColumnDef::new(Identities::Subject).string().not_null())
                .col(ColumnDef::new(Identities::Uid).string().not_null())
                .col(ColumnDef::new(Identities::CreatedAt).string().not_null())
                .primary_key(
                    Index::create()
                        .col(Identities::Provider)
                        .col(Identities::Subject),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(IdentitiesRebuilt::Table, Identities::Uid)
                        .to(Accounts::Table, Accounts::Uid)
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
    let copy = Query::insert()
        .into_table(IdentitiesRebuilt::Table)
        .columns([
            Identities::Provider,
            Identities::Subject,
            Identities::Uid,
            Identities::CreatedAt,
        ])
        .select_from(
            Query::select()
                .columns([
                    Identities::Provider,
                    Identities::Subject,
                    Identities::Uid,
                    Identities::CreatedAt,
                ])
                .from(Identities::Table)
                .to_owned(),
        )
        .map_err(|err| DbErr::Migration(format!("identities copy: {err}")))?
        .to_owned();
    manager.get_connection().execute(&copy).await?;
    manager
        .drop_table(Table::drop().table(Identities::Table).to_owned())
        .await?;
    manager
        .rename_table(
            Table::rename()
                .table(IdentitiesRebuilt::Table, Identities::Table)
                .to_owned(),
        )
        .await?;
    manager
        .create_index(
            Index::create()
                .table(Identities::Table)
                .col(Identities::Uid)
                .name("idx_identities_uid")
                .to_owned(),
        )
        .await
}
