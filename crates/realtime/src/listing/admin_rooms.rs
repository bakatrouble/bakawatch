//! The admin room listing: every room state, sorted by slug, one page at a
//! time with the total.

use bakawatch_schema::room::OwnerKind;
use bakawatch_store::Store;
use time::OffsetDateTime;

/// One room in the admin listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomSummary {
    /// Room slug.
    pub room_id: String,
    /// Owner id (account uid or anonymous user id).
    pub owner_id: String,
    /// Whether the owner is an account or anonymous.
    pub owner_kind: OwnerKind,
    /// Participants in the room now.
    pub participant_count: usize,
    /// When the room was created.
    pub created_at: OffsetDateTime,
    /// When the room was last written durably.
    pub updated_at: OffsetDateTime,
}

/// One page of the admin room listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomPage {
    /// The rooms on this page.
    pub rooms: Vec<RoomSummary>,
    /// Rooms in total, across pages.
    pub total: usize,
}

/// One page of rooms sorted by slug, `limit` long from `offset`. `None` when
/// the store read fails.
pub async fn list_rooms(store: &Store, limit: u64, offset: u64) -> Option<RoomPage> {
    let mut states = store.admin.list_room_states().await.ok()?;
    states.sort_by(|a, b| a.room_id.cmp(&b.room_id));
    let total = states.len();
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let offset = usize::try_from(offset).map_or(total, |offset| offset.min(total));
    let end = offset.saturating_add(limit).min(total);
    let rooms = states[offset..end]
        .iter()
        .map(|saved| RoomSummary {
            room_id: saved.room_id.clone(),
            owner_id: saved.owner_id.clone(),
            owner_kind: saved.owner_kind,
            participant_count: saved.participants.len(),
            created_at: saved.created_at,
            updated_at: saved.updated_at,
        })
        .collect();
    Some(RoomPage { rooms, total })
}
