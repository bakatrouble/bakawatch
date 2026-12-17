# Utilities and constants

Source files: `web/app/utils/roomTitle.ts`, `web/app/utils/mediaLink.ts`,
`web/app/utils/stageWait.ts`, `web/app/utils/myRooms.ts`,
`web/app/utils/instant.ts`, `web/app/constants.ts`. All helpers here are pure functions with no side
effects.

## `utils/roomTitle.ts`

| Symbol | Purpose | Inputs | Output |
| --- | --- | --- | --- |
| `roomTitle(slug, displayName)` | What the UI shows as the room title. | `string`, `string \| null \| undefined` | Trimmed display name when non-blank, else the slug. |
| `headerAuthor(author)` | Media author for the room header. | `string \| null \| undefined` | Trimmed author when non-blank, else `null` (header shows the title only). |

The slug stays the room id, the URL and the telemetry key; this helper only
decides the label.

## `utils/mediaLink.ts`

| Symbol | Purpose | Inputs | Output |
| --- | --- | --- | --- |
| `originalMediaLink(sourceUrl)` | Link to a media item's original page. | `string \| null \| undefined` | The trimmed URL when it parses and its protocol is `http:` or `https:`, else `null`. |

Only the source URL (what the user added) qualifies: local files have no source,
and the playable URL (a share or relay URL) is never an original, so callers pass
`sourceUrl` and nothing else.

## `utils/stageWait.ts`

State for the room stage while the current item has no playable source.

| Symbol | Definition |
| --- | --- |
| `StageItemState` | `{ingestStatus: string; sourceUrl: string; playableUrl: string}`. |
| `StageWait` | `{spinner: boolean; text: string \| null}`. |
| `stageWait(item)` | `item === null` or `ingestStatus === 'error'` → `{spinner: false, text: null}`. `'resolving'` → `{true, 'Resolving...'}`. No source and no playable URL (a local file waiting for the owner's copy) → `{true, "Waiting for the owner's file..."}`. Anything else → `{true, 'Preparing...'}`. |

## `utils/myRooms.ts`

| Symbol | Purpose |
| --- | --- |
| `PartitionedRooms` | `{permanent: MyRoomRow[]; temporary: MyRoomRow[]}`. |
| `partitionRooms(rooms)` | Splits rows by `room.permanent`, preserving the server (newest-first) order in each section. No limit: every owned room shows. |
| `currentlyPlaying(room)` | The "Currently playing" label: trimmed `room.currentItem?.name`, or `null` when absent/blank. The server already falls back to the item URL when the item has no name. |

`MyRoomRow` comes from `web/app/api/http/rooms.ts` (see [api.md](api.md)).

## `utils/instant.ts`

Wall-clock instants on the wire are RFC 3339 strings. The display code parses
them; there is no millisecond arithmetic on these fields.

| Symbol | Purpose | Output |
| --- | --- | --- |
| `parseInstant(text)` | `Date.parse`, as a `Date`. | `Date \| null` when the text is not an instant. |
| `formatInstantDate(text)` | The local date (admin identity link times). | Locale date, or the text as received. |
| `formatInstantLocal(text)` | The local date and time (the join-password stamp). | Locale date-time, or the text as received. |
| `formatInstantClock(text)` | `HH:MM:SS` in the local timezone (action-log rows). | Clock, or the text as received. |

An unparseable text is logged with `console.error` by `parseInstant`; the format
helpers then show the text as received. Dates use `Intl` with numeric
day/month/year (and hour, 2-digit minute and second for date-time), not luxon.

## `constants.ts`

| Symbol | Value | Purpose |
| --- | --- | --- |
| `PASSWORD_MIN_LENGTH_FLOOR` | `8` | The lowest minimum the server ever enforces (its floor for `AUTH__PASSWORD_MIN_LENGTH`). Used by `usePasswordMinLength` before `GET /api/auth/policy` answers, so the client never rejects a password the server accepts. The live value comes from the policy endpoint and the server stays authoritative on submit. |
