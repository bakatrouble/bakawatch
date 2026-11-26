//! Rebuild of `identities` with the foreign key to `accounts`.

use sea_orm_migration::prelude::*;
use sea_query::{ForeignKeyAction, Query};

use super::idens::{Accounts, Identities, IdentitiesRebuilt};

/// Rebuild `identities` with `uid REFERENCES accounts(uid) ON DELETE CASCADE`.
/// Rows whose account is gone are dropped with the copy.
pub(super) async fn rebuild_identities(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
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
