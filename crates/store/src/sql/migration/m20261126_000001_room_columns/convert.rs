//! Row conversion for the room-columns migration: every `rooms.state_json`
//! row becomes its columns and its child rows. The record is parsed with the
//! frozen structs below (the JSON as it was written before the migration),
//! never with the live schema types.

use std::collections::BTreeMap;

use sea_orm::{QueryResult, Value as SqlValue};
use sea_orm_migration::prelude::*;
use sea_query::{Expr, Query};
use serde::Deserialize;
use serde_json::Value as Json;

use super::idens::{
    PlaylistItemChapters, PlaylistItemSponsorSegments, PlaylistItems, RoomRoles, Rooms,
};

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
    /// SponsorBlock settings: stored verbatim (the same JSON the column holds).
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
    structural_revision: u64,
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
pub(super) async fn convert_rooms(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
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
    let sponsor_block = record
        .sponsor_block
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|err| DbErr::Migration(format!("room {slug:?}: sponsorBlock: {err}")))?;
    let update = Query::update()
        .table(Rooms::Table)
        .values([
            (
                Rooms::OwnerId,
                SqlValue::from(record.owner_id.clone()).into(),
            ),
            (Rooms::OwnerKind, kind_text(record.owner_kind).into()),
            (
                Rooms::OwnerUpdatedAt,
                SqlValue::from(record.owner_updated_at).into(),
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
            (Rooms::SponsorBlock, SqlValue::from(sponsor_block).into()),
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
                SqlValue::from(record.room_security.join_password_updated_at).into(),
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
            (
                Rooms::StructuralRevision,
                SqlValue::from(to_i64(record.structural_revision)).into(),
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
