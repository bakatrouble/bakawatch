# Room record and its value types

Files: `crates/schema/src/room/mod.rs`, `room/state.rs`, `room/split.rs`,
`room/playback.rs`, `room/presence.rs`, `room/sponsor.rs`,
`room/actionlog.rs`, `room/caller.rs`.

This module is the room vocabulary shared by the domain rules, the store, and
the schema. Rules that change a room live in `bakawatch-realtime`;
persistence lives in `bakawatch-store`.

## `room/mod.rs`

Re-exports: `ActionLogSnapshotEntry`, `action_log_newest_first`,
`persisted_newest_first`, `snapshot_entry`, `Caller`, `SiteRole`, `Playback`,
`CursorPointer`, `PresenceFields`, `SeekPreview`, `ViewerMediaPreference`,
`DurableRoom`, `EphemeralRoom`, `PendingSkip`, `SKIP_GRACE_MS`,
`SPONSOR_CATEGORIES`, `SkipRecord`, `SponsorBlockPatch`,
`SponsorBlockSettings`, `SponsorMode`, `SponsorPlayback`, `SponsorSegment`,
`ActionLogEntry`, `Creator`, `OwnerKind`, `Participant`,
`PlaybackWait`, `PlaylistChapter`, `PlaylistItem`, `Role`, `RoomSecurity`,
`RoomState`, `StallNotice`, `create_room_state`, `youtube_iframe_effective`.

### `RoomSecurityPublic`

The client-facing security view: exactly `{joinPasswordEnabled,
joinPasswordUpdatedAt, admissionVersion, defaultJoinRole}`. The hash and salt
are never included.

| Field | JSON | Notes |
| --- | --- | --- |
| `join_password_enabled` | `joinPasswordEnabled` | |
| `join_password_updated_at` | `joinPasswordUpdatedAt` | Optional, omitted when `None` |
| `admission_version` | `admissionVersion` | `u64` |
| `default_join_role` | `defaultJoinRole` | `Role` |

`public_projection(&RoomState) -> RoomSecurityPublic` copies the four public
fields out of `RoomState::room_security`.

## `room/state.rs`

### `OwnerKind`

`#[serde(rename_all = "lowercase")]`: `user` (default; logged-in owner) or
`anonymous` (browser-kept `userId + userSecret`).

### `Role`

`#[serde(rename_all = "lowercase")]`: `owner`, `moderator`, `guest`
(default). Owner and moderator may mutate; security operations stay owner-only.

### `Creator`

`{ id: String, kind: OwnerKind }` — audit record of who created the room,
stable across ownership transfers.

### `PlaylistChapter`

`{ startMs: u64, endMs: u64, title: String (default "") }`. Sorted by start,
inside the item duration, never overlapping the next.

### `PlaylistItem` (`room/playlist.rs`)

The merged view of one queue entry. Its fields are typed; the durable ones
are stored in SQL and the resolver ones in one Valkey key per item (see
`split`). JSON is camelCase; absent optional fields are omitted.

| Field | JSON | Half | Notes |
| --- | --- | --- | --- |
| `id` | `id` | durable | |
| `name` | `name` | durable | default `""` |
| `source_kind` | `sourceKind` | durable | `remote_url` or `local_file` |
| `source_url` | `sourceUrl` | durable | empty for local files |
| `duration_seconds` | `durationSeconds?` | durable | |
| `duration_ms` | `durationMs?` | durable | read as an alias of `durationSeconds` |
| `thumbnail_url` | `thumbnailUrl?` | durable | a minted image or a generated thumbnail |
| `author` | `author?` | durable | |
| `imported_from_playlist_id` | `importedFromPlaylistId?` | durable | |
| `local_media_id` | `localMediaId?` | durable | |
| `local_mime_type` | `localMimeType?` | durable | |
| `local_size_bytes` | `localSizeBytes?` | durable | |
| `local_origin_user_id` | `localOriginUserId?` | durable | |
| `chapters` | `chapters` | durable | omitted when empty |
| `sponsor_segments` | `sponsorSegments` | durable | omitted when empty |
| `playback_mode` | `playbackMode` | resolved | `direct`, `relay`, or empty |
| `playable_url` | `playableUrl` | resolved | |
| `ingest_status` | `ingestStatus` | resolved | `resolving`, `ready`, `error` |
| `ingest_error` | `ingestError?` | resolved | |
| `is_live` | `isLive?` | resolved | |
| `media_streams` | `mediaStreams` | resolved | omitted when empty |
| `text_tracks` | `textTracks` | resolved | omitted when empty |
| `audio_tracks` | `audioTracks` | resolved | omitted when empty |
| `unavailable_text_tracks` | `unavailableTextTracks` | resolved | omitted when empty |
| `default_stream_id` | `defaultStreamId?` | resolved | |

The `extra` map is gone. The bare `error` key has no writer and is not kept.
The media types (`MediaStream`, `TextTrack`, `AudioTrack`, `TrackKind`) are
in `room/media.rs`; the media crate imports them from there.

Methods:

| Method | Rule |
| --- | --- |
| `is_lazy_remote()` | `ingest_status == "resolving"` and `source_url` is non-blank (a local file waits for its provider; a ready or failed item has nothing left to run) |
| `is_live_broadcast()` | `is_live == Some(true)` |
| `known_duration_ms()` | `durationSeconds` (preferred, ×1000) or `durationMs`; non-finite or `<= 0` is unknown; result floored to `i64` |

### `PlaybackWait`

`{ sinceMs: i64, viewers: Vec<String> (sorted), capped: Vec<String> (sorted,
omitted when empty) }`. Set only while `paused` is true; cleared on resume,
play, or pause.

### `StallNotice`

`{ userIds: Vec<String>, atMs: i64 }` — the wait ended with viewers still
stalled past the cap.

### `Participant`

| Field | JSON | Notes |
| --- | --- | --- |
| `role` | `role` | `Role` |
| `username` | `username` | Optional, omitted when `None` |
| `connected_at` | `connectedAt` | RFC 3339 instant; decides prune succession order |
| `presence` | flattened | `PresenceFields` at the same level as the participant fields |

`Participant::new(role, connected_at)` sets `username: None` and default
presence.

### `ActionLogEntry`

Persisted entry shape: `{ action, actorId?, at, detail? }`. `at` is the
RFC 3339 instant of the entry; `detail` is an arbitrary JSON value.
`new(action, actor_id, at)` leaves `detail` as `None`.

### `RoomSecurity`

Durable security block:

| Field | JSON | Notes |
| --- | --- | --- |
| `join_password_enabled` | `joinPasswordEnabled` | |
| `join_password_updated_at` | `joinPasswordUpdatedAt` | optional |
| `admission_version` | `admissionVersion` | default `1` |
| `default_join_role` | `defaultJoinRole` | default `guest` |
| `join_password_hash` | `joinPasswordHash` | optional; PHC argon2id, server-side only |
| `join_password_salt` | `joinPasswordSalt` | optional; base64, server-side only |

`Default` gives `enabled: false`, `admissionVersion: 1`, role `guest`, no hash,
no salt.

### `RoomState`

The working record. Storage splits it: see the split section below.

| Field | JSON | Notes |
| --- | --- | --- |
| `room_id` | `roomId` | |
| `owner_id` | `ownerId` | Persisted owner; only ownership transfer changes it |
| `owner_kind` | `ownerKind` | |
| `owner_updated_at` | `ownerUpdatedAt` | |
| `creator` | `creator` | |
| `youtube_iframe` | `youtubeIframe` | Optional override; absent in old records → `None` |
| `sponsor_block` | `sponsorBlock` | Optional; `None` means defaults |
| `display_name` | `displayName` | Optional; `None` falls back to the slug; never logged or shipped to telemetry |
| `permanent` | `permanent` | default `false`; custom-slug rooms read as permanent via `is_permanent` regardless |
| `empty_since` | `emptySince` | Optional; set when the room becomes empty or at creation, cleared on join. Durable (a SQL column the sweep filters on) |
| `playlist` | `playlist` | Merged `PlaylistItem`s (durable fields plus resolver output) |
| `playback` | `playback` | |
| `participants` | `participants` | `HashMap<userId, Participant>` |
| `action_log` | `actionLog` | Append order (oldest first) |
| `room_security` | `roomSecurity` | |
| `created_at` | (not on the wire) | RFC 3339 instant of creation (durable, never changes) |
| `instance_id` | `instanceId` | The room instance uuid; set at creation, kept across renames. `Uuid::nil()` only for a record built in memory without a creator |
| `updated_at` | `updatedAt` | Last write, durable or ephemeral |
| `generation` | `generation` | |
| `revision` | `revision` | Live fence, default `0`; bumped on every commit (durable or ephemeral) |

`youtube_iframe_effective(state, default)` returns the override when set, else
the server default.

`create_room_state(room_id, owner_id, owner_kind, now_ms)`: `now_ms` is the
engine's integer clock; every stamped instant is
`instant::from_unix_millis(now_ms)`.
`owner_updated_at = now`, `created_at = now`, creator = owner, all optional settings `None`,
`permanent: false`, `empty_since: Some(now)`, empty playlist,
`playback.server_now_ms = now_ms`, no participants, empty action log, default
security, `updated_at = now`, `generation: 1`, `revision: 0`.

## Durable, resolved, and ephemeral split (`room/split.rs`, `room/items.rs`)

`DurableRoom` (SQL, see the store's [05-room-record.md](../store/05-room-record.md)):
`roomId`, `ownerId`, `ownerKind`, `ownerUpdatedAt`, `creator`, `youtubeIframe?`,
`sponsorBlock?`, `displayName?`, `permanent`, `emptySince?`, `playlist:
Vec<DurableItem>`, `roles: BTreeMap<String, Role>`, `roomSecurity`,
`instanceId`, `createdAt`, `updatedAt`.

`DurableItem`: the durable fields of a `PlaylistItem` (the list above, minus the
resolver fields).

`ResolvedItem` (one Valkey key per item, JSON): `ingestStatus`, `ingestError?`,
`playbackMode`, `playableUrl`, `mediaStreams`, `textTracks`, `audioTracks`,
`unavailableTextTracks`, `defaultStreamId?`, `isLive?`.
`ResolvedItem::pending(source_kind)` is the state of an item with no key:
`resolving`, `relay` for a local file and empty otherwise.

`EphemeralRoom` (Valkey `room:{id}:state`) fields: `playback`, `generation`,
`actionLog`, `participants: HashMap<String, EphemeralParticipant>`,
`updatedAt`, `revision` (default 0).

`EphemeralParticipant`: `username?`, `connectedAt`, `presence`.

`EphemeralRoom::empty(now)`: default playback, `generation: 1`, empty log,
no participants, `updatedAt: now`, `revision: 0`.

`split(&RoomState) -> SplitRoom { durable, ephemeral, resolved: HashMap<item id,
ResolvedItem> }`. Roles are projected out of participants; presence stays in
the ephemeral half.

`merge(DurableRoom, EphemeralRoom, &HashMap<String, ResolvedItem>) -> RoomState`:

* every stored role becomes a participant; presence comes from the live row
  when present;
* live participants with no stored role become `Role::Guest`;
* each durable item merges with its resolved entry, or with
  `ResolvedItem::pending` when there is none;
* `updatedAt = max(durable.updatedAt, ephemeral.updatedAt)`;
* `generation` and `revision` come from the ephemeral half,
  `emptySince`, and `createdAt` from the durable half.

Schema-side producers and consumers: `bakawatch-store` (see
`docs/architecture/rust/store/05-room-record.md`).

## Playback block (`room/playback.rs`)

`Playback` (camelCase):

| Field | JSON | Notes |
| --- | --- | --- |
| `paused` | `paused` | |
| `playback_rate` | `playbackRate` | |
| `timeline_anchor_ms` | `timelineAnchorMs` | `i64` |
| `server_now_ms` | `serverNowMs` | |
| `seek_preview` | `seekPreview` | Optional, omitted when `None` |
| `pointers` | `pointers` | `HashMap<userId, CursorPointer>`, omitted when empty |
| `wait` | `wait` | Optional `PlaybackWait` |
| `waived` | `waived` | `HashMap<userId, loadingSinceMs>` for stalls released with "Play anyway", omitted when empty |
| `stall_notice` | `stallNotice` | Optional `StallNotice` |
| `sponsor` | `sponsor` | Optional `Box<SponsorPlayback>` |

`Default`: `paused: true`, `playbackRate: 1.0`, anchors `0`, all
optional fields `None`/empty. The block is ephemeral; entering or leaving a
pointer or seek preview never bumps the revision.

## Presence value types (`room/presence.rs`)

| Type | JSON fields | Notes |
| --- | --- | --- |
| `SeekPreview` | `userId`, `targetMs`, `active`, `updatedAt` | Live seek-bar probe on `Playback` |
| `CursorPointer` | `x`, `y`, `updatedAt` | Normalized `0..=1` inside the picture rect; `updatedAt` drives the inactivity TTL |
| `ViewerMediaPreference` | `streamId?`, `textTrackId?`, `audioTrackId?`, `updatedAt` | Per viewer, per item; `updatedAt` has a serde default |
| `PresenceFields` | `paused`, `loading`, `loadingSinceMs`, `error?`, `currentTimeMs`, `updatedAt`, `preferences` (omitted when empty) | Flattened onto `Participant`; `loadingSinceMs` is `0` while not loading; `preferences` is `HashMap<itemId, ViewerMediaPreference>` |

All fields have serde defaults so pre-existing records parse unchanged.

## SponsorBlock (`room/sponsor.rs`)

| Item | Value / behaviour |
| --- | --- |
| `SPONSOR_CATEGORIES` | `sponsor`, `selfpromo`, `interaction`, `intro`, `outro`, `preview`, `filler`, `music_offtopic` (UI order) |
| `SKIP_GRACE_MS` | `2000` — grace between entering a skip segment and the server seeking past it |
| `SponsorMode` | lowercase `skip` / `show` / `off` |
| `SponsorMode::default_for(category)` | `skip` for `sponsor`, `selfpromo`, `interaction`; `show` for everything else |

`SponsorSegment`: `{ startMs: u64, endMs: u64, category: String, actionType:
String }`. Only `skip` actions are kept by the resolver; `actionType` stays on
the wire.

`SponsorBlockSettings`: `{ enabled: bool, categories: BTreeMap<String,
SponsorMode> (omitted when empty) }`. `Default` is `enabled: true`, no explicit
categories.

| Method | Behaviour |
| --- | --- |
| `mode(category)` | Explicit choice, else `default_for(category)` |
| `skips(category)` | `enabled && mode == Skip` |
| `effective()` | Every `SPONSOR_CATEGORIES` entry with its effective mode, for the snapshot |

`SponsorBlockPatch` (deserialize only): `{ enabled?: bool, categories:
BTreeMap<String, SponsorMode> (default) }`; absent parts stay unchanged; each
listed category value must be `skip`, `show` or `off` (serde enforces).

`PendingSkip`: `{ startMs, endMs, category, sinceMs }` — segment the room
entered and will seek past when the grace ends.

`SkipRecord`: `{ startMs, endMs, category, fromMs, atMs }` — last automatic
skip, kept for undo (`fromMs` is the playhead before the seek).

`SponsorPlayback`: `{ itemId, pending? (omitted when none), cancelled:
Vec<i64> (segment starts played through, omitted when empty), lastSkip?
(omitted when none) }`. Reset when the item changes.

## Action-log projection (`room/actionlog.rs`)

`ActionLogSnapshotEntry` (`room:snapshot`'s `actionLog` entry):

| Field | JSON | Notes |
| --- | --- | --- |
| `at` | `at` | RFC 3339 instant |
| `room_id` | `roomId` | |
| `actor_user_id` | `actorUserId` | optional |
| `actor_username` | `actorUsername` | optional; resolved from the room's participants |
| `action` | `action` | |
| `payload` | `payload` | always an object; serde default `{}` |
| `error` | `error` | optional string |

`snapshot_entry(state, entry)` rules:

* `payload` = the entry's `detail` when it is a JSON object; `{}` when detail
  is absent; `{"value": detail}` when detail is not an object.
* `error` is lifted from a string `"error"` field of an object detail. Any
  other type (number, object, null) decodes to no error; the read is lenient
  and never fails the envelope.
* `actor_username` is the current participant username when the actor is still
  in the room.

`persisted_newest_first(state)` reverses append order;
`action_log_newest_first(state)` maps it through `snapshot_entry`.

The private `DetailError` struct is the typed view used to lift `error`.

## Caller (`room/caller.rs`)

Not serialised (no serde derives); moved here so `bakawatch-auth` can resolve
sessions without depending on the WS engine.

`SiteRole`: `User` (default), `Admin` — no extra room rights; room roles still
decide mutations.

`Caller`:

| Variant | Fields | Owner kind |
| --- | --- | --- |
| `Anonymous` | `user_id`, `user_secret` | `OwnerKind::Anonymous` |
| `Account` | `user_id`, `site_role` | `OwnerKind::User` |

`user_id()` returns the id that becomes `owner_id` and `creator.id`;
`owner_kind()` maps the variant.
