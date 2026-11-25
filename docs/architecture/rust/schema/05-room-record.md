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
`ActionLogEntry`, `Creator`, `LoopMode`, `OwnerKind`, `Participant`,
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

### `PlaylistItem`

| Field | JSON | Notes |
| --- | --- | --- |
| `id` | `id` | |
| `name` | `name` | default |
| `source_kind` | `sourceKind` | default |
| `playback_mode` | `playbackMode` | default |
| `source_url` | `sourceUrl` | default |
| `playable_url` | `playableUrl` | default |
| `ingest_status` | `ingestStatus` | default |
| `chapters` | `chapters` | omitted when empty |
| `sponsor_segments` | `sponsorSegments` | omitted when empty |
| `extra` | flattened | every other field rides at top level |

Methods:

| Method | Rule |
| --- | --- |
| `local_media_id()` | `extra["localMediaId"]` as a string |
| `is_lazy_remote()` | `ingestStatus == "resolving"` and `sourceUrl` is non-blank (a local file waits for its provider; a ready or failed item has nothing left to run) |
| `is_live()` | `extra["isLive"] == true` |
| `duration_ms()` | `durationSeconds` (preferred, ×1000) or `durationMs`; non-finite or `<= 0` is unknown; result floored to `i64` |
| `ingest_error()` | `extra["ingestError"]` as a string |

### `LoopMode`

`#[serde(rename_all = "lowercase")]`: `off` (default), `once`, `always`.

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
| `connected_at` | `connectedAt` | Unix millis; decides prune succession order |
| `presence` | flattened | `PresenceFields` at the same level as the participant fields |

`Participant::new(role, connected_at)` sets `username: None` and default
presence.

### `ActionLogEntry`

Persisted entry shape: `{ action, actorId?, at, detail? }`. `at` is unix
millis; `detail` is an arbitrary JSON value. `new(action, actor_id, at)` leaves
`detail` as `None`.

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

The persisted working record (`room:{id}:state` in the old design; today split
between SQL and Valkey).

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
| `empty_since_ms` | `emptySinceMs` | Optional; set when the room becomes empty or at creation, cleared on join |
| `playlist` | `playlist` | |
| `playback` | `playback` | |
| `participants` | `participants` | `HashMap<userId, Participant>` |
| `action_log` | `actionLog` | Append order (oldest first) |
| `room_security` | `roomSecurity` | |
| `updated_at` | `updatedAt` | |
| `generation` | `generation` | |
| `structural_revision` | `structuralRevision` | |
| `revision` | `revision` | CAS fence; default `0`; bumped on every store write |

`youtube_iframe_effective(state, default)` returns the override when set, else
the server default.

`create_room_state(room_id, owner_id, owner_kind, now_ms)`:
`owner_updated_at = now_ms`, creator = owner, all optional settings `None`,
`permanent: false`, `empty_since_ms: Some(now_ms)`, empty playlist,
`playback.server_now_ms = now_ms`, no participants, empty action log, default
security, `updated_at = now_ms`, `generation: 1`, `structural_revision: 1`,
`revision: 0`.

## Durable/ephemeral split (`room/split.rs`)

`DurableRoom` (SQL `state_json`) fields: `roomId`, `ownerId`, `ownerKind`,
`ownerUpdatedAt`, `creator`, `youtubeIframe?`, `sponsorBlock?`, `displayName?`,
`permanent`, `playlist`, `roles: BTreeMap<String, Role>`, `roomSecurity`,
`structuralRevision`, `updatedAt`.

`EphemeralRoom` (Valkey `room:{id}:state`) fields: `playback`, `generation`,
`actionLog`, `emptySinceMs?`, `participants: HashMap<String,
EphemeralParticipant>`, `updatedAt`, `revision` (default 0).

`EphemeralParticipant`: `username?`, `connectedAt`, `presence`.

`EphemeralRoom::empty(now_ms)`: default playback, `generation: 1`, empty log,
`emptySinceMs: Some(now_ms)`, no participants, `updatedAt: now_ms`,
`revision: 0`.

`split(&RoomState) -> (DurableRoom, EphemeralRoom)` projects roles out of
participants and keeps presence in the ephemeral half.

`merge(DurableRoom, EphemeralRoom) -> RoomState`:

* every stored role becomes a participant; presence comes from the live row
  when present;
* live participants with no stored role become `Role::Guest`;
* `updatedAt = max(durable.updatedAt, ephemeral.updatedAt)`;
* `generation` and `revision` come from the ephemeral half,
  `structuralRevision` from the durable half.

Schema-side producers/consumers: `bakawatch-store` (see
`docs/architecture/rust/store/05-room-record.md`).

## Playback block (`room/playback.rs`)

`Playback` (camelCase):

| Field | JSON | Notes |
| --- | --- | --- |
| `paused` | `paused` | |
| `playback_rate` | `playbackRate` | |
| `timeline_anchor_ms` | `timelineAnchorMs` | `i64` |
| `server_now_ms` | `serverNowMs` | |
| `video_loop` | `videoLoop` | `LoopMode` |
| `seek_preview` | `seekPreview` | Optional, omitted when `None` |
| `pointers` | `pointers` | `HashMap<userId, CursorPointer>`, omitted when empty |
| `wait` | `wait` | Optional `PlaybackWait` |
| `waived` | `waived` | `HashMap<userId, loadingSinceMs>` for stalls released with "Play anyway", omitted when empty |
| `stall_notice` | `stallNotice` | Optional `StallNotice` |
| `sponsor` | `sponsor` | Optional `Box<SponsorPlayback>` |

`Default`: `paused: true`, `playbackRate: 1.0`, anchors `0`, loop `off`, all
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
| `at` | `at` | Unix millis |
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
