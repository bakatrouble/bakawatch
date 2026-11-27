# listing — admin and account room listings

Files: `crates/realtime/src/listing/mod.rs` (4 lines),
`crates/realtime/src/listing/admin_rooms.rs` (51 lines),
`crates/realtime/src/listing/owned_rooms.rs` (97 lines).

Purpose: two read-only projections used by the API: the admin room table and
the account's owned-room cards. No writes, no fan-out.

Depends on: `bakawatch_store::Store` (`store.admin.list_room_states`,
`store.rooms.list_owned_rooms`, `store.rooms.live_room_state`),
`bakawatch_store::repos::rooms::is_permanent`, `bakawatch_schema::room`,
`crate::resolve::thumbnail::item_thumbnail_url`.

## admin/rooms.rs

### Types

| Item | Shape | Notes |
| --- | --- | --- |
| `RoomSummary` | `struct { room_id: String, owner_id: String, owner_kind: OwnerKind, participant_count: usize, created_at: OffsetDateTime, updated_at: OffsetDateTime }` (`Clone, Debug, PartialEq, Eq`) | One row. `created_at` is `saved.created_at`; `updated_at` the last durable write. |
| `RoomPage` | `struct { rooms: Vec<RoomSummary>, total: usize }` | One page plus the total across pages. |

### Function

`list_rooms(store: &Store, limit: u64, offset: u64) -> Option<RoomPage>`

- Reads every room state via `store.admin.list_room_states()`, sorts by
  `room_id` (slug), computes `total` before slicing.
- `limit`/`offset` are converted with `usize::try_from`; an unconvertible limit
  becomes `usize::MAX`, an unconvertible offset becomes `total`; the offset is
  clamped to `total`, the end to `total`.
- Errors: `None` on any store read failure (the error is dropped, not mapped).
- Side effects: one store read per call; no writes.

## owned_rooms.rs

### Types

| Item | Shape | Notes |
| --- | --- | --- |
| `CurrentItemCard` | `struct { name: String, thumbnail_url: Option<String> }` | Name falls back to the source URL when blank. |
| `RoomCard` | `struct { room_id, display_name: Option<String>, created_at: OffsetDateTime, has_password: bool, permanent: bool, default_join_role: String, current_item: Option<CurrentItemCard>, viewer_count: usize }` | `created_at` from the registry row (`owner_updated_at`); the rest from the live record where available. |

### Functions

| Item | Signature | Purpose / side effects |
| --- | --- | --- |
| `owned_room_cards` | `async fn owned_room_cards(store: &Store, uid: &str, limit: usize) -> Option<Vec<RoomCard>>` | `store.rooms.list_owned_rooms(uid)`, re-filters to `owner_kind == User && owner_id == uid`, loads the live state per room (`live_room_state`, falling back to the registry record when the live read fails or is absent), builds cards, sorts newest `created_at` first then by id, truncates to `limit`. `None` when the registry read fails. |
| `card_of` | `fn card_of(saved: &RoomState, live: &RoomState) -> RoomCard` (private) | `has_password` = `join_password_hash.is_some()`; `permanent` = `is_permanent(live)`; `default_join_role` serialized through `serde_json` with `"guest"` fallback; `viewer_count` = participant count. |
| `current_item_of` | `fn current_item_of(state: &RoomState) -> Option<CurrentItemCard>` (private) | Playlist head; name = trimmed name or `source_url`; thumbnail from the item's `thumbnail_url` field via `item_thumbnail_url`. |

Side effects: N+1 live-state reads (one per owned room per call). No writes.
