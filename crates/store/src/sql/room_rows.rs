//! Row shapes of the durable room: the conversions between [`DurableRoom`]
//! and the `rooms` row plus its child rows (roles, playlist items, chapters,
//! sponsor segments). Pure; no I/O.
//!
//! The entity row types carry the domain enums of the schema crate (the
//! columns are typed, so a value outside its set fails the row query), the
//! timestamp wrappers, and the JSON settings value. The row and record types
//! differ only in shape, so the conversions here are field moves.

use std::collections::{BTreeMap, HashMap};

use bakawatch_schema::room::{
    Creator, DurableItem, DurableRoom, PlaylistChapter, RoomSecurity, SponsorBlockSettings,
    SponsorSegment,
};

use super::SqlStoreError;
use super::entities::sponsor_block::SponsorBlockJson;
use super::entities::{playlist_chapter, playlist_item, playlist_segment, room, room_role};
use super::instants;

/// Unsigned domain value to its signed column value (saturating: no room
/// reaches the bound, and a wrapped value would be worse).
pub(crate) fn sql_int(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// The room instance id as stored (its canonical text).
fn parse_instance_id(text: &str) -> Result<uuid::Uuid, SqlStoreError> {
    uuid::Uuid::parse_str(text)
        .map_err(|_| SqlStoreError::Corrupt(format!("room instance id {text:?} is not a uuid")))
}

fn rust_int(value: i64, what: &str) -> Result<u64, SqlStoreError> {
    u64::try_from(value).map_err(|_| SqlStoreError::Corrupt(format!("{what} is negative")))
}

/// The `rooms` row of a durable record at `revision`.
pub(crate) fn room_model(
    record: &DurableRoom,
    revision: i64,
) -> Result<room::Model, SqlStoreError> {
    Ok(room::Model {
        slug: record.room_id.clone(),
        owner_id: record.owner_id.clone(),
        owner_kind: record.owner_kind,
        owner_updated_at: instants::from_millis(record.owner_updated_at)?,
        creator_id: record.creator.id.clone(),
        creator_kind: record.creator.kind,
        youtube_iframe: record.youtube_iframe,
        sponsor_block: record.sponsor_block.clone().map(SponsorBlockJson::from),
        display_name: record.display_name.clone(),
        permanent: record.permanent,
        empty_since_ms: record
            .empty_since_ms
            .map(instants::from_millis)
            .transpose()?,
        join_password_enabled: record.room_security.join_password_enabled,
        join_password_updated_at: record
            .room_security
            .join_password_updated_at
            .map(instants::from_millis)
            .transpose()?,
        join_password_hash: record.room_security.join_password_hash.clone(),
        join_password_salt: record.room_security.join_password_salt.clone(),
        admission_version: sql_int(record.room_security.admission_version),
        default_join_role: record.room_security.default_join_role,
        revision,
        created_at: instants::from_millis(record.created_at)?,
        instance_id: record.instance_id.to_string(),
        updated_at: instants::from_millis(record.updated_at)?,
    })
}

/// The `room_roles` rows of a record.
pub(crate) fn role_models(record: &DurableRoom) -> Vec<room_role::Model> {
    record
        .roles
        .iter()
        .map(|(user_id, role)| room_role::Model {
            slug: record.room_id.clone(),
            user_id: user_id.clone(),
            role: *role,
        })
        .collect()
}

/// The `playlist_items` row of one item at `position`.
pub(crate) fn item_model(slug: &str, position: usize, item: &DurableItem) -> playlist_item::Model {
    playlist_item::Model {
        slug: slug.to_owned(),
        item_id: item.id.clone(),
        position: i64::try_from(position).unwrap_or(i64::MAX),
        name: item.name.clone(),
        source_kind: item.source_kind,
        source_url: item.source_url.clone(),
        duration_seconds: item.duration_seconds,
        duration_ms: item.duration_ms,
        thumbnail_url: item.thumbnail_url.clone(),
        author: item.author.clone(),
        imported_from_playlist_id: item.imported_from_playlist_id.clone(),
        local_media_id: item.local_media_id.clone(),
        local_mime_type: item.local_mime_type.clone(),
        local_size_bytes: item.local_size_bytes.map(sql_int),
        local_origin_user_id: item.local_origin_user_id.clone(),
    }
}

/// The chapter rows of one item, in `ord` order.
pub(crate) fn chapter_models(
    slug: &str,
    item_id: &str,
    chapters: &[PlaylistChapter],
) -> Vec<playlist_chapter::Model> {
    chapters
        .iter()
        .enumerate()
        .map(|(ord, chapter)| playlist_chapter::Model {
            slug: slug.to_owned(),
            item_id: item_id.to_owned(),
            ord: i64::try_from(ord).unwrap_or(i64::MAX),
            start_ms: sql_int(chapter.start_ms),
            end_ms: sql_int(chapter.end_ms),
            title: chapter.title.clone(),
        })
        .collect()
}

/// The sponsor-segment rows of one item, in `ord` order.
pub(crate) fn segment_models(
    slug: &str,
    item_id: &str,
    segments: &[SponsorSegment],
) -> Vec<playlist_segment::Model> {
    segments
        .iter()
        .enumerate()
        .map(|(ord, segment)| playlist_segment::Model {
            slug: slug.to_owned(),
            item_id: item_id.to_owned(),
            ord: i64::try_from(ord).unwrap_or(i64::MAX),
            start_ms: sql_int(segment.start_ms),
            end_ms: sql_int(segment.end_ms),
            category: segment.category,
            action_type: segment.action_type,
        })
        .collect()
}

/// The child rows of one room, as the loader groups them: roles in any
/// order, items by position, chapters and segments by `ord`.
#[derive(Default)]
pub(crate) struct RoomChildren {
    pub roles: Vec<room_role::Model>,
    pub items: Vec<playlist_item::Model>,
    pub chapters: Vec<playlist_chapter::Model>,
    pub segments: Vec<playlist_segment::Model>,
}

/// Rebuild a durable record from its room row and its child rows.
pub(crate) fn record_from_rows(
    room: &room::Model,
    children: &RoomChildren,
) -> Result<DurableRoom, SqlStoreError> {
    let sponsor_block = room.sponsor_block.clone().map(SponsorBlockSettings::from);
    let mut roles = BTreeMap::new();
    for row in &children.roles {
        roles.insert(row.user_id.clone(), row.role);
    }
    let chapters = group_by_item(
        &children.chapters,
        |row| row.item_id.as_str(),
        |row| PlaylistChapter {
            start_ms: row.start_ms.max(0).unsigned_abs(),
            end_ms: row.end_ms.max(0).unsigned_abs(),
            title: row.title.clone(),
        },
    );
    let segments = group_by_item(
        &children.segments,
        |row| row.item_id.as_str(),
        |row| SponsorSegment {
            start_ms: row.start_ms.max(0).unsigned_abs(),
            end_ms: row.end_ms.max(0).unsigned_abs(),
            category: row.category,
            action_type: row.action_type,
        },
    );
    let mut playlist = Vec::with_capacity(children.items.len());
    for row in &children.items {
        playlist.push(DurableItem {
            id: row.item_id.clone(),
            name: row.name.clone(),
            source_kind: row.source_kind,
            source_url: row.source_url.clone(),
            duration_seconds: row.duration_seconds,
            duration_ms: row.duration_ms,
            thumbnail_url: row.thumbnail_url.clone(),
            author: row.author.clone(),
            imported_from_playlist_id: row.imported_from_playlist_id.clone(),
            local_media_id: row.local_media_id.clone(),
            local_mime_type: row.local_mime_type.clone(),
            local_size_bytes: row
                .local_size_bytes
                .map(|bytes| rust_int(bytes, "local size"))
                .transpose()?,
            local_origin_user_id: row.local_origin_user_id.clone(),
            chapters: chapters.get(&row.item_id).cloned().unwrap_or_default(),
            sponsor_segments: segments.get(&row.item_id).cloned().unwrap_or_default(),
        });
    }
    Ok(DurableRoom {
        room_id: room.slug.clone(),
        owner_id: room.owner_id.clone(),
        owner_kind: room.owner_kind,
        owner_updated_at: instants::to_millis(room.owner_updated_at),
        creator: Creator {
            id: room.creator_id.clone(),
            kind: room.creator_kind,
        },
        youtube_iframe: room.youtube_iframe,
        sponsor_block,
        display_name: room.display_name.clone(),
        permanent: room.permanent,
        empty_since_ms: room.empty_since_ms.map(instants::to_millis),
        playlist,
        roles,
        room_security: RoomSecurity {
            join_password_enabled: room.join_password_enabled,
            join_password_updated_at: room.join_password_updated_at.map(instants::to_millis),
            admission_version: rust_int(room.admission_version, "admission version")?,
            default_join_role: room.default_join_role,
            join_password_hash: room.join_password_hash.clone(),
            join_password_salt: room.join_password_salt.clone(),
        },
        created_at: instants::to_millis(room.created_at),
        instance_id: parse_instance_id(&room.instance_id)?,
        updated_at: instants::to_millis(room.updated_at),
    })
}

/// Group child rows by their item id, keeping the row order within an item.
fn group_by_item<R, T>(
    rows: &[R],
    item_of: impl Fn(&R) -> &str,
    make: impl Fn(&R) -> T,
) -> HashMap<String, Vec<T>> {
    let mut map: HashMap<String, Vec<T>> = HashMap::new();
    for row in rows {
        map.entry(item_of(row).to_owned())
            .or_default()
            .push(make(row));
    }
    map
}
