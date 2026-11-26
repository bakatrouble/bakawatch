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
mod idens;
mod identities;
mod items_ddl;
mod rooms_ddl;

use sea_orm_migration::prelude::*;

use idens::Rooms;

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
        rooms_ddl::add_room_columns(manager).await?;
        items_ddl::create_child_tables(manager).await?;
        convert::convert_rooms(manager).await?;
        rooms_ddl::replace_owner_index(manager).await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Rooms::Table)
                    .drop_column(Rooms::StateJson)
                    .to_owned(),
            )
            .await?;
        identities::rebuild_identities(manager).await
    }
}
