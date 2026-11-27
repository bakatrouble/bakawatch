# Room record and its value types

Files: `crates/schema/src/room/mod.rs`, `room/state.rs`, `room/participant.rs`,
`room/security_record.rs`, `room/actionlog.rs` (`ActionLogEntry`), `room/split.rs`,
`room/playback.rs`, `room/presence.rs`, `room/sponsor.rs`,
`room/action_detail.rs`, `room/actionlog.rs`, `room/caller.rs`.

This module is the room vocabulary shared by the domain rules, the store, and
the schema. Rules that change a room live in `bakawatch-realtime`;
persistence lives in `bakawatch-store`.

## `room/mod.rs`

Re-exports: `ActionLogSnapshotEntry`, `Caller`, `SiteRole`, `Playback`,
`CursorPointer`, `PresenceFields`, `SeekPreview`, `ViewerMediaPreference`,
`DurableRoom`, `EphemeralRoom`, `PendingSkip`, `SKIP_GRACE_MS`,
`SPONSOR_CATEGORIES`, `SkipRecord`, `SponsorBlockPatch`,
`SponsorBlockSettings`, `SponsorMode`, `SponsorPlayback`, `SponsorSegment`,
`ActionLogEntry`, `Creator`, `OwnerKind`, `Participant`,
`PlaybackWait`, `PlaylistChapter`, `PlaylistItem`, `Role`, `RoomSecurity`,
`RoomState`, `StallNotice`, `create_room_state`, `youtube_iframe_effective`.

The typed action detail is not re-exported from `room`: writers and readers
name it through `bakawatch_schema::room::action_detail` (the enum, the
per-action detail structs, `TransferReason`, `WaitEndReason`, `ResolveStatus`).

### `RoomSecurityPublic` (moved to `shared/room/security.rs`)

The client-facing security view, shared by the WS snapshot, the admission
notice and the HTTP snapshot: exactly `{joinPasswordEnabled,
joinPasswordUpdatedAt, admissionVersion, defaultJoinRole}`. The hash and salt
are never included.

| Field | JSON | Notes |
| --- | --- | --- |
| `join_password_enabled` | `joinPasswordEnabled` | |
| `join_password_updated_at` | `joinPasswordUpdatedAt` | Optional, omitted when `None` |
| `admission_version` | `admissionVersion` | `u64` |
| `default_join_role` | `defaultJoinRole` | `Role` |

`impl From<&RoomState> for RoomSecurityPublic` copies the four public fields
out of `RoomState::room_security`; callers write `RoomSecurityPublic::from(state)`.

## `room/state.rs` (`RoomState`, `OwnerKind`, `Role`)

The participant types moved to `room/participant.rs`, `RoomSecurity` to
`room/security_record.rs`, and `ActionLogEntry` to `room/actionlog.rs`; the
sections below describe them under their former heading.


### `OwnerKind`

`#[serde(rename_all = "lowercase")]`: `user` (default; logged-in account) or
`anonymous` (browser-kept `userId + userSecret`). Used for the creator record and
the caller's account kind; it is not stored per owner.

### `Role`

`#[serde(rename_all = "lowercase")]`: `owner`, `moderator`, `guest`
(default). Owners are equal: any owner may change settings, roles, kick, and manage
the playlist. Moderators may mutate; the room keeps at least one owner.

### `Creator`

`{ id: String, kind: OwnerKind }` — audit record of who created the room. The
creator starts as an owner; the record does not change when owners change.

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
| `source_kind` | `sourceKind` | durable | `remoteUrl` or `localFile` |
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
RFC 3339 instant of the entry; `detail` is `Option<ActionLogDetail>`
(see the action-detail section below). `new(action, actor_id, at)` leaves
`detail` as `None`; `with_detail(detail, actor_id, at)` takes the action code
from the typed detail, so the two can never disagree.

`ActionLogEntry` has no `Deserialize` impl; it converts from a stored record with
`TryFrom<serde_json::Value>`, which reports an `EntryError` when the record does
not parse or its detail does not match. The room's log reader
(`room::actionlog::deserialize_action_log`, used by `RoomState::action_log` and
`EphemeralRoom::action_log`) parses each stored record and decodes its `detail`
against the entry's `action` through `ActionLogDetail::decode`. A record that
does not parse, or whose detail does not match its action code (a code this
version does not record, an extra field), is dropped with a warning, so one
stale row never breaks a room read.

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
| (no owner field) | | Owners are the participants with role `owner`; see `participants` |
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

`create_room_state(room_id, creator_id, creator_kind, now_ms)`: `now_ms` is the
engine's integer clock; every stamped instant is
`instant::from_unix_millis(now_ms)`.
`created_at = now`, creator = `creator_id`, all optional settings `None`,
`permanent: false`, `empty_since: Some(now)`, empty playlist,
`playback.server_now_ms = now_ms`, the creator as one offline owner participant
(`Participant::offline(Role::Owner)`), empty action log, default security,
`updated_at = now`, `generation: 1`, `revision: 0`.

## Durable, resolved, and ephemeral split (`room/split.rs`, `room/items.rs`)

`DurableRoom` (SQL, see the store's [05-room-record.md](../store/05-room-record.md)):
`roomId`, `creator`, `youtubeIframe?`,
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

`SplitRoom::from(&RoomState)` → `SplitRoom { durable, ephemeral, resolved: HashMap<item id,
ResolvedItem> }`. Roles are projected out of participants; presence stays in
the ephemeral half.

`RoomState::merge(DurableRoom, EphemeralRoom, &HashMap<String, ResolvedItem>)`:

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

## Typed action detail (`room/action_detail.rs`)

`ActionLogDetail` is one enum variant per action code this server records
(21 variants). Each variant wraps a small camelCase struct, serialized
untagged so the variant's struct *is* the stored `detail` object:

| Action code | Detail struct |
| --- | --- |
| `participant.kick`, `participant.role` | `ParticipantTargetDetail` `{targetId, role}`; an owner promotion after a departure is `participant.role` with no actor |
| `playback:pause`, `playback:unpause` | `PlaybackPauseDetail` `{atMs, clientCurrentTimeMs?}` |
| `playback:seek` | `PlaybackSeekDetail` `{fromMs, toMs}` |
| `playback:rate` | `PlaybackRateDetail` `{playbackRate}` |
| `playback.skip` | `PlaybackSkipDetail` `{category, startMs, fromMs, toMs}` |
| `playback.skip.cancelled` | `PlaybackSkipCancelledDetail` `{category, startMs, endMs}` |
| `playback.skip.undone` | `PlaybackSkipUndoneDetail` `{category, fromMs, toMs}` |
| `playback:wait:start` | `PlaybackWaitStartDetail` `{viewers, itemId}` |
| `playback:wait:end` | `PlaybackWaitEndDetail` `{reason, waitedMs, viewers?, capped?}` |
| `playlist.add` | `PlaylistAddDetail` `{itemId, url?, localMediaId?, importedFromPlaylistId?}` |
| `playlist.resolve` | `PlaylistResolveDetail` `{itemId, status, error?, localMediaId?}` |
| `playlist.reorder` | `PlaylistReorderDetail` `{from, to}` |
| `playlist.remove`, `playlist.retry` | `PlaylistItemDetail` `{itemId}` |
| `playlist.advance` | `PlaylistAdvanceDetail` `{itemId, reason}` |
| `playlist.item_error` | `PlaylistItemErrorDetail` `{itemId, error}` |
| `playlist.item_duration` | `PlaylistItemDurationDetail` `{itemId, durationSeconds}` |
| `playlist.item_title` | `PlaylistItemTitleDetail` `{itemId, title}` |

`ActionLogDetail::action()` returns the code recorded beside the detail, and
`ActionLogEntry::with_detail` uses it, so writers construct a value instead of
a JSON map and never repeat the code. The two moderation actions share
`ParticipantTargetDetail` but keep separate variants; `playlist.remove` and
`playlist.retry` do the same with `PlaylistItemDetail`.

`ActionLogDetail::decode(action, value) -> Option<ActionLogDetail>` dispatches
on the action code and decodes with `deny_unknown_fields`. `None` means the
code is not recorded or the shape does not match, and the entry is dropped on
read. The stored detail and the snapshot payload are both `ActionLogDetail`;
no wrapper type and no verbatim fallback exist.

`TransferReason` (`prune`, `cleanup`, `joinMissing`), `WaitEndReason`
(`resumed`, `capped`, `released`, `cancelled`) and `ResolveStatus` (`ready`,
`error`) live here; they were previously a `TransferReason` enum in
`bakawatch-realtime` and plain strings in the detail objects.

## Action-log projection (`room/actionlog.rs`)

`ActionLogSnapshotEntry` (`room:snapshot`'s `actionLog` entry):

| Field | JSON | Notes |
| --- | --- | --- |
| `at` | `at` | RFC 3339 instant |
| `room_id` | `roomId` | |
| `actor_user_id` | `actorUserId` | optional |
| `actor_username` | `actorUsername` | optional; resolved from the room's participants |
| `action` | `action` | |
| `payload` | `payload` | optional; the entry's `ActionLogDetail` |

`ActionLogSnapshotEntry::of(state, entry)` copies the entry's detail into `payload` and
resolves `actor_username` from the room's participants when the actor still
has a username set. There is no projection of the payload: no
`{"value": detail}` wrapper for non-objects and no `error` lift — the error
text, where an action has one, lives in the typed payload
(`playlist.resolve.error`, `playlist.item_error.error`), and the web list reads
it from there.

`RoomState::persisted_action_log()` reverses append order (`room/state.rs`);
`Vec<ActionLogSnapshotEntry>::from(&RoomState)` maps it through
`ActionLogSnapshotEntry::of`. The `From` impl sits in `room/actionlog.rs` beside
the snapshot type.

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

`user_id()` returns the id that becomes `creator.id` and the first owner;
`owner_kind()` maps the variant to the creator kind.
