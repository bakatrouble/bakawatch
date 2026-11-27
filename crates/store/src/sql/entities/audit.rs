//! The `audits` table: one row per admin audit entry.
//!
//! The autoincrement id keeps the append order (oldest first). The entry's
//! fields are columns: who acted, the action, the target, and the time as a
//! date-time.

use bakawatch_schema::audit::AuditAction;
use sea_orm::Set;
use sea_orm::entity::prelude::*;

use crate::repos::audit::AuditEntry;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "audits")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    /// The acting account's id, or `cli`.
    pub actor: String,
    /// The admin action (`admin.create`, `room.delete`, ...).
    pub action: AuditAction,
    /// What the action was done to.
    pub target: String,
    /// When it happened (`timestamp with time zone`).
    pub occurred_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

impl From<Model> for AuditEntry {
    fn from(row: Model) -> Self {
        Self {
            actor: row.actor,
            action: row.action,
            target: row.target,
            occurred_at: row.occurred_at,
        }
    }
}

impl From<&AuditEntry> for ActiveModel {
    fn from(entry: &AuditEntry) -> Self {
        Self {
            actor: Set(entry.actor.clone()),
            action: Set(entry.action),
            target: Set(entry.target.clone()),
            occurred_at: Set(entry.occurred_at),
            ..Default::default()
        }
    }
}
