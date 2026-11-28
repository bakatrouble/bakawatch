//! Versioned SQL migrations, run at startup (SQLite, Postgres).
//!
//! [`Migrator::up`] applies every pending migration in order; SeaORM tracks
//! them in the `seaql_migrations` table, so restarts are no-ops. One file per
//! migration, named `m<date>_<seq>_<name>.rs` after its
//! `MigrationName`, in the order listed in [`Migrator::migrations`]. A
//! migration stays one file whatever its length: migration files are exempt
//! from the 400-line cap (PLAN.md). Migrations are never edited once
//! released; a schema change adds a new file.
//!
//! The migrations use only builder types that map cleanly to both SQLite and
//! Postgres (string/text, boolean, big integers, doubles, an autoincrement
//! big-integer audit key), so the one set applies unchanged on both backends;
//! no dialect-specific statements. The shared iden enum for the accounts table
//! lives here; each migration declares the tables it creates or changes.

mod m20261119_000001_init;
mod m20261120_000001_account_display_name;
mod m20261126_000001_room_columns;
mod m20261127_000001_typed_columns;
mod m20261128_000001_rename_empty_since;
mod m20261129_000001_camel_item_source_kind;
mod m20261130_000001_owner_roles;
mod m20261201_000001_cohost_role;

use sea_orm_migration::prelude::*;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261119_000001_init::Migration),
            Box::new(m20261120_000001_account_display_name::Migration),
            Box::new(m20261126_000001_room_columns::Migration),
            Box::new(m20261127_000001_typed_columns::Migration),
            Box::new(m20261128_000001_rename_empty_since::Migration),
            Box::new(m20261129_000001_camel_item_source_kind::Migration),
            Box::new(m20261130_000001_owner_roles::Migration),
            Box::new(m20261201_000001_cohost_role::Migration),
        ]
    }
}

/// Accounts table columns, shared by the init migration and the display-name
/// migration.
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
