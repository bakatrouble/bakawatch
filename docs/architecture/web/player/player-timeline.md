# Timeline features: chapters, SponsorBlock, shared pointer

Files: `web/src/player/chapters.ts` (173 lines),
`web/src/player/sponsorblock.ts` (242), `web/src/player/cursor-point.ts` (138).

Three pure geometry/parse modules. They turn wire payloads into seekbar segments, Sponsor
segment marks and normalised pointer coordinates; the skin components draw the results and
the room store feeds them.

## `chapters.ts`

### Types

| Type | Fields |
| --- | --- |
| `ChapterMark` | `startSec`, `endSec`, `title` (empty when the extractor had none) |
| `SeekSegment` | `index`, `startSec`, `endSec`, `startPct`, `widthPct`, `gapStartPx`, `gapEndPx` |

`CHAPTER_GAP_PX = 1` — the clear gap at each chapter boundary, split as half per side, so
boundaries read as separate segments.

### Functions

| Function | Behaviour |
| --- | --- |
| `parseChapters(raw)` | Wire `{startMs, endMs, title}` → `ChapterMark[]`; drops non-finite, negative or non-increasing spans; sorts by start; returns `[]` for fewer than two chapters |
| `chapterIndexAt(chapters, seconds)` | Index whose `[start, end)` contains the time; the last chapter also matches its exact `end`; `-1` when none or non-finite time |
| `chapterLabel(chapter, index)` | Title, else `"Chapter <n>"` (1-based) |
| `seekSegments(chapters, duration)` | One segment per chapter clamped to `0..duration`, with percentages and gap pixels; without chapters or a known duration, one whole-width segment (`startPct 0`, `widthPct 100`, no gaps) |
| `segmentStyle(segment)` | CSS `{ left, width }`: percentage plus/minus the gap pixels (`calc(<pct>% ± <px>px)`) |
| `coveredWithin(segment, seconds)` | Share `0..100` of the segment up to `seconds`, clamped; 0 for non-finite input or zero length |
| `previewLabel(chapters, seconds, timeText)` | `"<Chapter title> · <time>"` inside a chapter, else the time alone |
| `segmentIndexAt(segments, percent)` | Segment containing a 0..100 position, else `-1` |

The whole-timeline fallback is what keeps the plain seekbar byte-identical in behaviour
when an item has no chapter data.

Consumers: `SkinTimeSlider.vue` (`seekSegments`, `segmentStyle`, `coveredWithin`,
`segmentIndexAt`, `previewLabel`), `SkinTimeDisplay.vue` (`chapterIndexAt`, `chapterLabel`),
`RoomPlayer.vue` / `RoomPlayerArea.vue` (prop plumbing).

## `sponsorblock.ts`

### Types and constants

| Export | Meaning |
| --- | --- |
| `SponsorMode` | `'skip'` (server seeks past it), `'show'` (drawn only), `'off'` (not drawn, not skipped) |
| `SponsorMark` | `startSec`, `endSec`, `category`, `mode` |
| `SponsorBlockSettings` | `enabled`, `categories: Record<string, SponsorMode>` |
| `SponsorSkipView` | `startSec`, `endSec`, `category`, `atMs: number \| null` |
| `SponsorPlaybackView` | `itemId`, `pending`, `lastSkip` |
| `SPONSOR_CATEGORIES` | `sponsor`, `selfpromo`, `interaction`, `intro`, `outro`, `preview`, `filler`, `music_offtopic` |
| `SPONSOR_CATEGORY_LABELS` | Human labels for those ids |
| `SPONSOR_CATEGORY_COLORS` | `#00d400`, `#ffff00`, `#cc00ff`, `#00ffff`, `#0202ed`, `#008fd6`, `#7300ff`, `#ff9900` |
| `DEFAULT_SPONSOR_SETTINGS` | `enabled: true`; `skip` for sponsor, self-promo, interaction; `show` for the rest |

### Functions

| Function | Behaviour |
| --- | --- |
| `sponsorModeOf(settings, category)` | Room's explicit mode, else the default, else `'show'` |
| `parseSponsorSettings(raw)` | Requires an object with a boolean `enabled`; keeps only known categories with valid modes |
| `parseSponsorSegments(raw)` | `{startMs, endMs, category, actionType}` → marks without mode; drops malformed spans and unknown categories; sorts by start |
| `visibleSponsorMarks(segments, settings)` | `[]` when the room disabled SponsorBlock; otherwise adds the mode per category and drops `off` |
| `parseSkip(raw)` (internal) | One skip view or `null` |
| `parseSponsorPlayback(raw)` | Room clock's `sponsor` block: `itemId` (default `''`), `pending`, `lastSkip` |
| `formatClock(seconds)` | `m:ss`, or `h:mm:ss` from an hour on; negative/non-finite → `0:00` |
| `sponsorCategoryLabel(category)` | Label, else the raw id |
| `sponsorMarkLabel(mark)` | `"<Category> · <start>–<end>"` |
| `sponsorMarkAt(marks, seconds)` | The mark containing the time (`[start, end)`); the first wins when segments overlap |
| `sponsorMarkStyle(mark, duration)` | `{ left, width, background }` in percent of the duration, clamped to `0..duration`; `null` for an unknown duration; white for unknown categories |

Consumers: `stores/room.ts` (`sponsorSettings`, `sponsor`, `sponsorMarks` computed),
`SkinTimeSlider.vue` (bars + hover legend), `SkinSponsorSkip.vue` (`show`-mode segments),
`RoomPlayerArea.vue` (prop plumbing).

## `cursor-point.ts`

Geometry and timing for the shared pointer (`cursor:point`, SYNC-270).

| Export | Value / behaviour |
| --- | --- |
| `CURSOR_POINT_TTL_MS` | `3000` — matches the server's `CURSOR_POINT_TTL_MS` |
| `CURSOR_POINT_FADE_MS` | `500` — the marker fades over the last part of the TTL |
| `CURSOR_POINT_SEND_INTERVAL_MS` | `50` — outgoing throttle while moving |
| `CURSOR_POINT_HEARTBEAT_MS` | `1000` — refresh while the pointer rests |
| `PictureRect` | `{ left, top, width, height }` |
| `NormalizedPoint` | `{ x, y }` in `0..1` |
| `RemotePointer` | `NormalizedPoint` + `userId`, `updatedAt` |
| `pictureRect(stageW, stageH, videoW, videoH)` | Letterboxed/pillarboxed picture rect centred in the stage, via `min(stageW/videoW, stageH/videoH)`; any unknown or non-positive size returns the full stage |
| `toNormalized(localX, localY, rect)` | Stage-local pixels → `0..1`, or `null` when outside the picture rect |
| `fromNormalized(point, rect)` | `0..1` → stage-local `{ left, top }` |
| `pointerOpacity(updatedAt, nowMs)` | `1` until `TTL - FADE`, linear to `0` at the TTL; a future timestamp (clock skew) reads as fresh; non-finite age reads as fresh |
| `toRemotePointers(raw)` | `room:control`'s `pointers` map → `RemotePointer[]`; drops entries with empty ids, non-unit `x`/`y` or a non-finite `updatedAt`; non-object input yields `[]` |

Consumers: `RoomPointerLayer.vue` (`pictureRect`, `fromNormalized`),
`composables/useCursorPointer.ts` (`toNormalized`, the send/heartbeat constants),
`stores/room-pointers.ts` (`pointerOpacity`, `toRemotePointers`, TTL fade with the server
clock estimate). The marker size and colours are CSS in `RoomPointerLayer.vue`.
