//! Versioned SQL migrations, run at startup (SQLite, Postgres).
//!
//! [`Migrator::up`] applies every pending migration in order; SeaORM
//! tracks them in the `seaql_migrations` table, so restarts are no-ops.
//! Two migrations exist today (`m20261119_000001_init` and
//! `m20261120_000001_account_display_name`); later schema changes add new
//! ones, never edits. They use only builder
//! types that map cleanly to both SQLite and Postgres (string/text,
//! boolean, big integers, an autoincrement big-integer audit key), so the
//! same set applies unchanged on both backends — no dialect-specific
//! statements (no `AUTOINCREMENT`, no expression index: the
//! case-insensitive claim rests on the plain unique `username_lower`
//! column index, populated by the repository code).

use sea_orm_migration::prelude::*;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261119_000001_init::Migration),
            Box::new(m20261120_000001_account_display_name::Migration),
        ]
    }
}

#[derive(DeriveIden)]
enum Accounts {
    Table,
    Uid,
    Username,
    UsernameLower,
    DisplayName,
    PasswordHash,
    SiteRole,
    Disabled,
    CreatedAt,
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

mod m20261119_000001_init {
    use super::{
        DbErr, MigrationName, MigrationTrait, SchemaManager, async_trait, create_accounts,
        create_audits, create_identities, create_rooms,
    };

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
}

/// Accounts table plus the case-insensitive username index.
pub(super) async fn create_accounts(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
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
pub(super) async fn create_identities(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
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
pub(super) async fn create_rooms(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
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
pub(super) async fn create_audits(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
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

mod m20261120_000001_account_display_name {
    use super::{
        Accounts, ColumnDef, DbErr, MigrationName, MigrationTrait, SchemaManager, Table,
        async_trait,
    };

    pub struct Migration;

    impl MigrationName for Migration {
        fn name(&self) -> &'static str {
            "m20261120_000001_account_display_name"
        }
    }

    #[async_trait::async_trait]
    impl MigrationTrait for Migration {
        async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
            manager
                .alter_table(
                    Table::alter()
                        .table(Accounts::Table)
                        .add_column(ColumnDef::new(Accounts::DisplayName).string())
                        .to_owned(),
                )
                .await?;
            Ok(())
        }

        async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
            manager
                .alter_table(
                    Table::alter()
                        .table(Accounts::Table)
                        .drop_column(Accounts::DisplayName)
                        .to_owned(),
                )
                .await?;
            Ok(())
        }
    }
}
