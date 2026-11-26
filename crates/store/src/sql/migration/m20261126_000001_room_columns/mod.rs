//! Room state dissolved into columns and tables.
//!
//! * `rooms` gains the durable scalars as columns (creator, owner timestamp,
//!   join-password record, admission and role settings, structural revision).
//!   The SponsorBlock settings stay one JSON text column.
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

mod convert;

use sea_orm_migration::prelude::*;
use sea_query::{Expr, ForeignKeyAction, Query};

/// The `rooms` row as this migration sees it.
#[derive(DeriveIden)]
pub(super) enum Rooms {
    Table,
    Slug,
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
    StructuralRevision,
    UpdatedAt,
    StateJson,
}

#[derive(DeriveIden)]
pub(super) enum RoomRoles {
    Table,
    Slug,
    UserId,
    Role,
}

#[derive(DeriveIden)]
pub(super) enum PlaylistItems {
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
pub(super) enum PlaylistItemChapters {
    Table,
    Slug,
    ItemId,
    Ord,
    StartMs,
    EndMs,
    Title,
}

#[derive(DeriveIden)]
pub(super) enum PlaylistItemSponsorSegments {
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
        convert::convert_rooms(manager).await?;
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
            .big_integer()
            .not_null()
            .default(0)
            .to_owned(),
        ColumnDef::new(Rooms::YoutubeIframe).boolean().to_owned(),
        ColumnDef::new(Rooms::SponsorBlock).text().to_owned(),
        ColumnDef::new(Rooms::JoinPasswordEnabled)
            .boolean()
            .not_null()
            .default(false)
            .to_owned(),
        ColumnDef::new(Rooms::JoinPasswordUpdatedAt)
            .big_integer()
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
        ColumnDef::new(Rooms::StructuralRevision)
            .big_integer()
            .not_null()
            .default(1)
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
