//! Row shapes of the durable room: the conversions between [`DurableRoom`]
//! and the `rooms` row plus its child rows (roles, playlist items, chapters,
//! sponsor segments). Pure; no I/O.
//!
//! Each entity type converts itself (see the `Model` impls in the
//! [`entities`](super::entities) module); this module only assembles a record
//! from a room row and the child rows that belong to it.

use std::collections::{BTreeMap, HashMap};

use bakawatch_schema::room::{DurableRoom, SponsorBlockSettings};

use crate::sql::entities::{playlist_chapter, playlist_item, playlist_segment, room, room_role};
use crate::sql::{SqlStore, SqlStoreError};

/// The child rows of one room, as the loader groups them: roles in any
/// order, items by position, chapters and segments by `ord`.
#[derive(Default)]
pub(crate) struct RoomChildren {
    pub roles: Vec<room_role::Model>,
    pub items: Vec<playlist_item::Model>,
    pub chapters: Vec<playlist_chapter::Model>,
    pub segments: Vec<playlist_segment::Model>,
}

impl SqlStore {
    /// The `room_roles` rows of a record.
    pub(crate) fn role_models(record: &DurableRoom) -> Vec<room_role::Model> {
        record
            .roles
            .iter()
            .map(|(user_id, role)| room_role::Model::from_role(&record.room_id, user_id, *role))
            .collect()
    }

    /// Rebuild a durable record from its room row and its child rows.
    pub(crate) fn record_from_rows(
        room: &room::Model,
        children: RoomChildren,
    ) -> Result<DurableRoom, SqlStoreError> {
        let (creator, room_security) = room.record_parts()?;
        let mut roles = BTreeMap::new();
        for row in children.roles {
            let (user_id, role) = row.into_pair();
            roles.insert(user_id, role);
        }
        let mut chapters = group_by_item(
            children.chapters,
            |row| row.item_id.as_str(),
            playlist_chapter::Model::into_chapter,
        );
        let mut segments = group_by_item(
            children.segments,
            |row| row.item_id.as_str(),
            playlist_segment::Model::into_segment,
        );
        let mut playlist = Vec::with_capacity(children.items.len());
        for row in children.items {
            let item_chapters = chapters.remove(&row.item_id).unwrap_or_default();
            let item_segments = segments.remove(&row.item_id).unwrap_or_default();
            playlist.push(row.into_item(item_chapters, item_segments)?);
        }
        Ok(DurableRoom {
            room_id: room.slug.clone(),
            owner_id: room.owner_id.clone(),
            owner_kind: room.owner_kind,
            owner_updated_at: room.owner_updated_at,
            creator,
            youtube_iframe: room.youtube_iframe,
            sponsor_block: room.sponsor_block.clone().map(SponsorBlockSettings::from),
            display_name: room.display_name.clone(),
            permanent: room.permanent,
            empty_since: room.empty_since,
            playlist,
            roles,
            room_security,
            created_at: room.created_at,
            instance_id: room.instance_id.0,
            updated_at: room.updated_at,
        })
    }
}

/// Group child rows by their item id, keeping the row order within an item.
fn group_by_item<R, T>(
    rows: Vec<R>,
    item_of: impl Fn(&R) -> &str,
    make: impl Fn(R) -> T,
) -> HashMap<String, Vec<T>> {
    let mut map: HashMap<String, Vec<T>> = HashMap::new();
    for row in rows {
        let key = item_of(&row).to_owned();
        map.entry(key).or_default().push(make(row));
    }
    map
}
