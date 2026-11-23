//! The rooms an account owns, shaped as the account page's cards read them.

use bakawatch_schema::room::{OwnerKind, RoomState};
use bakawatch_store::slugs::is_permanent;
use bakawatch_store::{LiveRoomState, RoomRegistry};

use crate::playlist_thumbnail::item_thumbnail_url;

/// The current playlist item as a card shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentItemCard {
    /// Item name, falling back to its source URL.
    pub name: String,
    /// Server thumbnail, when one was stamped.
    pub thumbnail_url: Option<String>,
}

/// One owned room, as the account page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomCard {
    /// Room slug.
    pub room_id: String,
    /// Display name from the live state.
    pub display_name: Option<String>,
    /// Owner stamp time (ms).
    pub created_at: i64,
    /// Whether a join password is set.
    pub has_password: bool,
    /// Whether the room is permanent.
    pub permanent: bool,
    /// Default join role as its wire string (`guest` when unreadable).
    pub default_join_role: String,
    /// The item at the current index, if any.
    pub current_item: Option<CurrentItemCard>,
    /// Participants in the room now.
    pub viewer_count: usize,
}

/// The rooms `uid` owns, newest first, at most `limit`. Card fields read the
/// live record, falling back to the registry record when the live state is
/// gone. `None` when the registry read fails.
pub async fn owned_room_cards<S>(backend: &S, uid: &str, limit: usize) -> Option<Vec<RoomCard>>
where
    S: RoomRegistry + LiveRoomState,
{
    let states = backend.list_owned_rooms(uid).await.ok()?;
    let mut cards = Vec::with_capacity(states.len());
    // `list_owned_rooms` returns only this account's user-owned rooms; the
    // filter re-asserts that contract.
    for saved in states
        .into_iter()
        .filter(|saved| saved.owner_kind == OwnerKind::User && saved.owner_id == uid)
    {
        let live = match backend.live_room_state(&saved.room_id).await {
            Ok(Some(live)) => live,
            _ => saved.clone(),
        };
        cards.push(card_of(&saved, &live));
    }
    cards.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.room_id.cmp(&b.room_id))
    });
    cards.truncate(limit);
    Some(cards)
}

fn card_of(saved: &RoomState, live: &RoomState) -> RoomCard {
    RoomCard {
        room_id: saved.room_id.clone(),
        display_name: live.display_name.clone(),
        created_at: saved.owner_updated_at,
        has_password: live.room_security.join_password_hash.is_some(),
        permanent: is_permanent(live),
        // `Role` serializes to a plain string in practice; anything else
        // (or a serialization failure) reads as `"guest"`, never panics.
        default_join_role: serde_json::to_value(live.room_security.default_join_role)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "guest".to_owned()),
        current_item: current_item_of(live),
        viewer_count: live.participants.len(),
    }
}

/// The card's current-item projection: the playlist head, with the
/// name falling back to the source URL.
fn current_item_of(state: &RoomState) -> Option<CurrentItemCard> {
    let item = state.playlist.first()?;
    let name = if item.name.trim().is_empty() {
        item.source_url.clone()
    } else {
        item.name.clone()
    };
    Some(CurrentItemCard {
        name,
        thumbnail_url: item_thumbnail_url(item).map(str::to_owned),
    })
}
