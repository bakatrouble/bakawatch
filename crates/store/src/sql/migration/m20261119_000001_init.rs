//! `m20261119_000001_init`: the first schema. Accounts with the
//! case-insensitive username index, identities with the uid index, rooms with
//! the owner and empty-since indexes, and the audit log.
//!
//! The room table written here is the pre-split shape (`state_json` and the
//! extracted columns); `m20261126_000001_room_columns` converts it.

use sea_orm_migration::prelude::*;

use super::Accounts;

#[derive(DeriveIden)]
enum Identities {
    Table,
    Provider,
    Subject,
    Uid,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Rooms {
    Revision,
    Table,
    Slug,
    OwnerId,
    OwnerKind,
    Permanent,
    DisplayName,
    EmptySinceMs,
    StateJson,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Audits {
    Table,
    Id,
    Entry,
}

/// Accounts table plus the case-insensitive username index.
async fn create_accounts(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(Accounts::Table)
                .col(
                    ColumnDef::new(Accounts::Uid)
                        .string()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(Accounts::Username).string().not_null())
                .col(ColumnDef::new(Accounts::UsernameLower).string().not_null())
                .col(ColumnDef::new(Accounts::PasswordHash).string().not_null())
                .col(ColumnDef::new(Accounts::SiteRole).string().not_null())
                .col(ColumnDef::new(Accounts::Disabled).boolean().not_null())
                .col(ColumnDef::new(Accounts::CreatedAt).string().not_null())
                .to_owned(),
        )
        .await?;
    manager
        .create_index(
            Index::create()
                .table(Accounts::Table)
                .col(Accounts::UsernameLower)
                .unique()
                .name("idx_accounts_username_lower")
                .to_owned(),
        )
        .await?;
    Ok(())
}

/// Identities table plus the uid index.
async fn create_identities(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(Identities::Table)
                .col(ColumnDef::new(Identities::Provider).string().not_null())
                .col(ColumnDef::new(Identities::Subject).string().not_null())
                .col(ColumnDef::new(Identities::Uid).string().not_null())
                .col(ColumnDef::new(Identities::CreatedAt).string().not_null())
                .primary_key(
                    Index::create()
                        .col(Identities::Provider)
                        .col(Identities::Subject),
                )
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
        .await?;
    Ok(())
}

/// Rooms table plus the owner and empty-since indexes.
async fn create_rooms(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(Rooms::Table)
                .col(
                    ColumnDef::new(Rooms::Slug)
                        .string()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(Rooms::OwnerId).string().not_null())
                .col(ColumnDef::new(Rooms::OwnerKind).string().not_null())
                .col(ColumnDef::new(Rooms::Permanent).boolean().not_null())
                .col(ColumnDef::new(Rooms::DisplayName).string())
                .col(ColumnDef::new(Rooms::EmptySinceMs).big_integer())
                .col(ColumnDef::new(Rooms::StateJson).text().not_null())
                .col(
                    ColumnDef::new(Rooms::Revision)
                        .big_integer()
                        .not_null()
                        .default(0),
                )
                .col(ColumnDef::new(Rooms::CreatedAt).big_integer().not_null())
                .col(ColumnDef::new(Rooms::UpdatedAt).big_integer().not_null())
                .to_owned(),
        )
        .await?;
    manager
        .create_index(
            Index::create()
                .table(Rooms::Table)
                .col(Rooms::OwnerId)
                .name("idx_rooms_owner")
                .to_owned(),
        )
        .await?;
    manager
        .create_index(
            Index::create()
                .table(Rooms::Table)
                .col(Rooms::EmptySinceMs)
                .name("idx_rooms_empty_since")
                .to_owned(),
        )
        .await?;
    Ok(())
}

/// Audit log table.
async fn create_audits(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(Audits::Table)
                .col(
                    ColumnDef::new(Audits::Id)
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                .col(ColumnDef::new(Audits::Entry).text().not_null())
                .to_owned(),
        )
        .await?;
    Ok(())
}

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &'static str {
        "m20261119_000001_init"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        create_accounts(manager).await?;
        create_identities(manager).await?;
        create_rooms(manager).await?;
        create_audits(manager).await?;
        Ok(())
    }
}
