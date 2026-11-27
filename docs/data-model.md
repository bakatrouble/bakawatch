# Data model

Current data model of bakawatch, read from the code. Two views: the Rust structs
that hold room, account and media state, and the Valkey keys that store them
(`src/storage/valkey/keys.rs`). Field names are the camelCase wire names where serde
renames them.

## 1. Domain structs

```mermaid
classDiagram
    direction LR

    class RoomState {
        +String roomId
        +String ownerId
        +OwnerKind ownerKind
        +i64 ownerUpdatedAt
        +Creator creator
        +Option~bool~ youtubeIframe
        +Option~String~ displayName
        +Vec~PlaylistItem~ playlist
        +Playback playback
        +Map~String,Participant~ participants
        +Vec~ActionLogEntry~ actionLog
        +RoomSecurity roomSecurity
        +i64 updatedAt
        +u64 generation
        +u64 revision
        +Uuid instanceId
    }

    class Creator {
        +String id
        +OwnerKind kind
    }

    class PlaylistItem {
        +String id
        +String name
        +String sourceKind
        +String sourceUrl
        +Option~f64~ durationSeconds
        +Option~String~ localMediaId
        +String playbackMode
        +String playableUrl
        +String ingestStatus
        +Vec~MediaStream~ mediaStreams
    }

    class Playback {
        +bool paused
        +f64 playbackRate
        +i64 timelineAnchorMs
        +i64 serverNowMs
        +Option~SeekPreview~ seekPreview
    }

    class Participant {
        +Role role
        +Option~String~ username
        +Option~String~ avatarStyle
        +i64 connectedAt
        +PresenceFields presence
    }

    class ActionLogEntry {
        +String action
        +Option~String~ actorId
        +i64 at
        +Option~StoredActionLogDetail~ detail
    }

    class ActionLogDetail {
        <<enum>>
        +OwnershipTransferred
        +ParticipantKick
        +ParticipantRole
        +PlaybackPause
        +PlaybackSeek
        +PlaylistAdd
        +PlaylistResolve
        +...
    }

    class RoomSecurity {
        +bool joinPasswordEnabled
        +Option~i64~ joinPasswordUpdatedAt
        +u64 admissionVersion
        +Role defaultJoinRole
        +Option~String~ joinPasswordHash
        +Option~String~ joinPasswordSalt
    }

    class StoredAccount {
        +String uid
        +String username
        +String passwordHash
        +String siteRole
        +bool disabled
        +String createdAt
    }

    class LocalMediaMeta {
        +String id
        +String roomId
        +String ownerUserId
        +String name
        +Option~u64~ sizeBytes
        +Option~String~ contentType
    }

    class ProxyPayload {
        +String url
        +Option~String~ playlistBody
        +Option~String~ referer
        +Option~String~ userAgent
    }

    class ViewerMediaPreference {
        +Option~String~ streamId
        +Option~String~ textTrackId
        +Option~String~ audioTrackId
        +i64 updatedAt
    }

    RoomState "1" *-- "1" Creator
    RoomState "1" *-- "0..*" PlaylistItem : playlist
    RoomState "1" *-- "1" Playback
    RoomState "1" *-- "0..*" Participant : participants
    RoomState "1" *-- "0..*" ActionLogEntry : actionLog (capped)
    ActionLogEntry "1" --> "0..1" ActionLogDetail : detail (known)
    RoomState "1" *-- "1" RoomSecurity
    note for PlaylistItem "extra holds durationSeconds, ingestError, thumbnailUrl, author"
    LocalMediaMeta "0..*" --> "1" RoomState : roomId
    ViewerMediaPreference "0..*" --> "1" RoomState : roomId
```

Enums: `OwnerKind` (`user`, `anonymous`), `Role` (`owner`, `moderator`,
`guest`), `TransferReason` (`prune`, `cleanup`, `join-missing`),
`WaitEndReason` (`resumed`, `capped`, `released`, `cancelled`), `ResolveStatus`
(`ready`, `error`). An action-log `detail` is `ActionLogDetail` when this
version models the action code and an untouched JSON value otherwise
(`StoredActionLogDetail::Unstructured`). Playlist item ids are
`item-{revision}` (`playlist/cmd.rs`), unique within a room.

## 2. Valkey keys

```mermaid
erDiagram
    ROOM_INDEX ||--o{ ROOM_STATE : "room:index lists room ids"
    ROOM_STATE ||--o| ROOM_IDENTITY : "room:{id}:identity"
    ROOM_STATE ||--o| ROOM_PRESENCE : "room:{id}:presence"
    ROOM_STATE ||--o{ VIEWER_CAPABILITY : "viewer:{room}:{user}"
    ROOM_STATE ||--o| VIEWER_MEMBERS : "viewer:{room}:members"
    ROOM_STATE ||--o{ PLAYLIST_PREVIEW : "playlist:room:{room}:previews"
    ROOM_STATE ||--o{ LOCAL_MEDIA_ROOM_IDS : "media:local:room:{room}:ids"
    ROOM_STATE ||--o{ LOCAL_MEDIA_OWNER : "media:local:room:{room}:owner:{user}"
    ROOM_STATE ||--o{ YTDLP_LEASE : "media:ytdlp:resolve-lease:{room}:{item}"
    ROOM_STATE ||--o{ MY_ROOMS : "user:{uid}:rooms"

    USER_INDEX ||--o{ USER : "user:index lists uids"
    USER ||--o| USER_NAME : "user:name:{lower} -> uid"
    USER ||--o| USER_IDENTITIES : "user:{uid}:identities"
    USER ||--o{ MY_ROOMS : "user:{uid}:rooms"
    USER ||--o{ SESSION : "session:{id}"

    LOCAL_MEDIA ||--o{ LOCAL_MEDIA_BLOCK : "media:local:block:{id}:{start}"
    LOCAL_MEDIA ||--o| LOCAL_MEDIA_BLOCKS : "media:local:blocks:{id}"
    LOCAL_MEDIA_ROOM_IDS ||--o{ LOCAL_MEDIA : "room membership"

    PROXY_TOKEN ||--o| PROXY_BY_URL : "media:proxy:by-url:{sha256}"

    ROOM_INDEX {
        string name "room:index"
    }
    ROOM_STATE {
        string name "room:{roomId}:state (EphemeralRoom)"
    }
    ROOM_RESOLVED {
        string name "room:{roomId}:resolved:{itemId} (ResolvedItem)"
    }
    ROOM_IDENTITY {
        string name "room:{roomId}:identity"
    }
    ROOM_PRESENCE {
        string name "room:{roomId}:presence"
    }
    VIEWER_CAPABILITY {
        string name "viewer:{roomId}:{userId}"
    }
    VIEWER_MEMBERS {
        string name "viewer:{roomId}:members"
    }
    PLAYLIST_PREVIEW {
        string name "playlist:preview:{previewId} (PreviewRecord)"
    }
    LOCAL_MEDIA {
        string name "media:local:{id} (LocalMediaMeta)"
    }
    LOCAL_MEDIA_BLOCK {
        string name "media:local:block:{id}:{start}"
    }
    YTDLP_LEASE {
        string name "media:ytdlp:resolve-lease:{roomId}:{itemId}"
    }
    MY_ROOMS {
        string name "user:{uid}:rooms"
    }
    USER {
        string name "user:{uid} (StoredAccount)"
    }
    USER_NAME {
        string name "user:name:{lowercase name}"
    }
    USER_IDENTITIES {
        string name "user:{uid}:identities"
    }
    SESSION {
        string name "session:{id}"
    }
    PROXY_TOKEN {
        string name "media:proxy:{token} (ProxyPayload)"
    }
    PROXY_BY_URL {
        string name "media:proxy:by-url:{sha256}"
    }
```

## 3. Operational keys (no domain entity)

| Key | Purpose |
| --- | --- |
| `room:pending-prunes` | Rooms queued for owner succession, scored by prune deadline (60 s after the owner leaves) |
| `user:index` | Every account uid |
| `audit:admin` | Admin action audit trail |
| `playlist:preview:{id}` | Playlist import preview, short-lived |
| `auth:fail:ip:{ip}`, `auth:fail:user:{name}` | Login failure counters |
| `rate:{key}` | Rate-limit buckets |
| `media:ytdlp:lock:{hash}`, `media:ytdlp:neg:{hash}` | yt-dlp single-flight lock and negative cache |
| `media:ytdlp:pending-resolves` | Resolves in progress |
| `app:alive` | Liveness marker |

## Notes

- Room state changes go through compare-and-set Lua scripts (`revision`,
  `generation`).
- `playlist[].extra` is a flat map: durations, ingest errors and thumbnail
  URLs live there, not in dedicated fields.
- The action log is capped (`ROOM_ACTION_LOG_LIMIT`, default 500).
- Telemetry redacts user ids, secrets and tokens; room ids are sent as slugs
  (see `docs/telemetry.md`).
- SQL metadata (SQLite) connections: migrations run on a dedicated single
  connection, which is closed before the runtime pool opens. Schema DDL
  (drop and recreate, index creation) on a pool lets a connection work from a
  stale schema ("index already exists", reproduced in 3 of 10 full test runs).
  The runtime pool keeps 8 connections: about 9,900 concurrent `find_room`
  reads per second against 5,900 on one connection (16 tasks, 6,400 reads,
  SYNC-198 probe).
