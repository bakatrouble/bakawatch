# Player media models

Files: `web/app/player/media-choices.ts` (220 lines),
`web/app/player/caption-selection.ts` (86), `web/app/player/caption-choices.ts` (35),
`web/app/player/audio-choices.ts` (35), `web/app/player/auto-tracks.ts` (88),
`web/app/player/track-filter.ts` (22), `web/app/player/subtitle-style.ts` (161),
`web/app/player/vtt-words.ts` (89), `web/app/player/videojs-choices.ts` (19).

This group describes *what* can be selected (streams, audio, captions), *what the viewer
chose*, and how those choices reach the player and the room. The socket traffic for
preferences lives in `composables/useViewerMediaPreferences.ts`, outside this folder; the
modules here are the data shapes and the module-level hand-offs it uses.

## `media-choices.ts`

### Types

| Type | Fields |
| --- | --- |
| `StreamChoice` | `id`, `label`, `src`, `height: number \| null`, `adaptive` |
| `CaptionChoice` | `id`, `label`, `language: string \| null`, `kind`, `isDefault`, `src` |
| `AudioChoice` | `id`, `label`, `language: string \| null`, `isDefault`, `autoDubbed`, `src: string \| null`, `streams: StreamChoice[]` |
| `ItemMediaChoices` | `streams`, `captions`, `audios`, `unavailableCaptions: string[]`, `defaultStreamId: string \| null` |
| `StoredMediaPreference` | `streamId`, `textTrackId`, `audioTrackId` (each `string \| null`) |

`AudioChoice.src` is `null` for paired yt-dlp renditions (switched in place through the
HLS master) and a minted per-track master URL for Jellyfin renditions (swapping the
source). `AudioChoice.streams` is that rendition's own quality ladder (Jellyfin: one
master per quality carrying its audio); empty for paired renditions. `unavailableCaptions`
holds labels of image subtitles (PGS, VobSub, DVB).

### Parsers

| Function | Input | Behaviour |
| --- | --- | --- |
| `parseItemMediaChoices(raw)` | one playlist row's extras | Builds `ItemMediaChoices`; unknown shapes yield empty lists |
| `parseLabels(raw)` (internal) | unknown | Non-empty trimmed strings |
| `parseAudioChoices(raw)` (internal) | unknown | Keeps server order, skips malformed entries, trims `src` to `null` when empty |
| `parseStoredPreference(raw)` (internal) | unknown | `null` when no usable id survives |
| `parseOwnPreferences(frame, selfUid)` | snapshot frame + own id | `Map<itemId, StoredMediaPreference>` for this viewer only |

`parseItemMediaChoices` reads `mediaStreams` (id required; `height` only when finite;
`adaptive` only when `true`), `textTracks` (kind defaults to `'subtitles'`),
`audioTracks`, `unavailableTextTracks` and `defaultStreamId`. Labels fall back to the id.

`parseOwnPreferences` looks up `frame.participants`, which may be an array (matched on
`userId`) or an id-keyed map, then reads `entry.preferences` as an item-id-keyed map and
parses each value. Entries with all three ids null are skipped.

## `caption-selection.ts`

The three-state per-item subtitle model plus device-level defaults.

```ts
export type CaptionSelection =
    | { kind: 'default' }   // no choice yet — the item's default track applies
    | { kind: 'off' }
    | { kind: 'track'; id: string };
export type CaptionPick = { kind: 'off' } | { kind: 'on' } | { kind: 'track'; label: string };
```

| Export | Behaviour |
| --- | --- |
| `DEFAULT_CAPTION_SELECTION` | `{ kind: 'default' }` |
| `CAPTIONS_OFF_SELECTION` | `{ kind: 'off' }` |
| `defaultCaptionTrack(tracks)` | First `isDefault` track, else the first track, else `null` |
| `sameLanguage(left, right)` (internal) | Case-insensitive equality, also on the base subtag (`en` ≈ `en-US`) |
| `matchesPreferredLanguage(track, preferred)` (internal) | By language when the track has one, else by label |
| `captionSelectionForDevice(enabled, language, tracks)` | `off` → off; `null`/other → default; `on` → preferred-language track, else the item default, else the first track, else default |
| `engineLabels(tracks)` | Engine label per track id: the server label, and the second and later tracks sharing a label get ` #n` (counted from 2, never reusing a label another track carries) |
| `engineLabelOf(track, tracks)` / `trackForEngineLabel(label, tracks)` | One track's engine label; the track an engine label names (or `null`) |
| `captionLabelForSelection(selection, tracks)` | Engine label of the chosen track, the default track's for `default`, `null` for `off` |
| `captionLanguageForTrack(track)` | The BCP-47 tag, or the label when the track has no language |

`CaptionPick` names tracks by **engine label**, because the player engine only knows labels.
Engine labels are unique per item (`engineLabels`), so a label names one track: two tracks
both called "English" are shown and picked as "English" and "English #2". The preferences
composable maps the label back with `trackForEngineLabel`.

Consumers: `RoomPlayer.vue` (prop default), `VideoJsPlayer.vue`
(`wantedCaptionLabel`), `useViewerMediaPreferences`, `RoomPlayerArea.vue`.

## `caption-choices.ts`

Module-level hand-off from the control bar to the preferences composable.

| Export | Behaviour | Side effects |
| --- | --- | --- |
| `registerCaptionPicker(next \| null)` | Stores the handler the composable registers while mounted | module variable |
| `requestCaptionPick(pick)` | Calls the handler if registered | handler invocation |
| `published` (module ref) | Labels of image subtitles the player cannot show | – |
| `publishUnavailableCaptions(labels)` | Replaces that list | ref write |
| `useUnavailableCaptions()` | `{ published }` for the skin menu | none |

Callers of `requestCaptionPick`: `SkinCaptionsButton.vue`, `useSkinShortcuts.ts` (the `c`
key), `SkinTrackMenu.vue`. They apply the pick to their own media element first (so the
YouTube bridge keeps working) and then report it.

## `audio-choices.ts`

Same pattern for switchable audio renditions.

| Export | Behaviour |
| --- | --- |
| `publishSwitchableAudio(audios, selected)` | Publishes only renditions whose `src !== null`, plus the effective selection id |
| `registerAudioChooser(next \| null)` | Stores the chooser |
| `chooseSwitchableAudio(id)` | Calls the chooser if registered |
| `useSwitchableAudio()` | `{ published, selectedId }` for the menu and the settings state |

Paired yt-dlp renditions never reach `published`, so their native menu is unchanged.

## `auto-tracks.ts`

Splits menu entries into manual and "Auto-generated" groups.

| Export | Behaviour |
| --- | --- |
| `AutoMenuKind` | `'audio' \| 'captions'` |
| `SplittableMenuEntry` | `{ id, label, kind?: string \| null }` |
| `currentAutoDubbedAudioLabels` (internal ref) | `ReadonlySet<string>` of labels whose every snapshot entry is auto-dubbed |
| `setAutoDubbedAudioLabels(labels)` | Replaces the set |
| `useAutoDubbedAudioLabels()` | The ref itself, for reactive readers |
| `autoDubbedLabelSet(audios)` | Labels where the auto-dubbed count equals the total count |
| `isAutoEntry(entry, menuKind, autoLabels)` | Captions: `kind === 'captions'`; audio: label in the set |
| `splitMenuEntries(entries, menuKind, autoLabels)` | `{ manual, auto }`, server order preserved; the `Off` row (no kind) always lands in manual |

The set is published by `useViewerMediaPreferences`, the only owner of per-item audio
snapshots; the store's audio labels equal the HLS `NAME`, which equals the snapshot label,
so matching is by label. A label shared by an auto-dubbed and a manual track stays manual.

Consumers: `SkinTrackMenu.vue` (`splitMenuEntries`, `useAutoDubbedAudioLabels`).

## `track-filter.ts`

```ts
export interface FilterableTrack { label: string; language: string | null }
export function filterTracks<T extends FilterableTrack>(tracks: T[], query: string): T[]
```

Case-insensitive substring match on the label, then on the trimmed language code. An empty
(whitespace-only) query returns a copy of the full list. Pure; covered by
`track-filter.test.ts`.

## `subtitle-style.ts`

Persisted style for the Vue cue overlay and the style dialog.

```ts
export type SubtitleFont = 'sans' | 'serif' | 'mono';
export type SubtitleAlign = 'left' | 'center' | 'right';
export interface SubtitleStyle {
    font: SubtitleFont;
    sizePercent: number;      // 50..200, step 10
    color: string;            // #rrggbb
    background: string;       // #rrggbb
    backgroundOpacity: number; // 0..100
    align: SubtitleAlign;
}
export const SUBTITLE_STYLE_KEY = 'bakawatch.subtitleStyle';
```

| Export | Behaviour |
| --- | --- |
| `DEFAULT_SUBTITLE_STYLE` | `sans`, 100, `#ffffff`, `#000000`, 75, `center` |
| `isHexColor`, `clampInt` (internal) | Validation helpers |
| `parseSubtitleStyle(raw)` | Per-field validation with defaults; size clamped to 50..200 and snapped to a multiple of 10 |
| `serializeSubtitleStyle(style)` | JSON of the six fields |
| `storage()` (internal) | `globalThis.localStorage` or `null` (private mode / no DOM) |
| `loadSubtitleStyle()` | Reads, parses, falls back to a copy of the defaults on any error |
| `saveSubtitleStyle(style)` | Writes the key; quota errors are swallowed |
| `subtitleStyle` | Shared `ref` initialised from `loadSubtitleStyle()` |
| `resetSubtitleStyle()` | Replaces the ref with a copy of the defaults |
| `FONT_STACKS` (internal) | `sans` → Inter/system, `serif` → Georgia, `mono` → UI monospace |
| `hexToRgb` (internal) | `[r, g, b]`, black on parse failure |
| `subtitleOverlayStyle(style)` | `CSSProperties`: `fontFamily`, `fontSize: calc(1.125rem * sizePercent/100)`, `backgroundColor: rgba(...)`, `color`, `textAlign` |

Module side effect: `watch(subtitleStyle, saveSubtitleStyle, { deep: true })` — every
change (from the dialog bindings or `resetSubtitleStyle`) is written to `localStorage`
immediately. The ref is module-level, so all players and the dialog share one value.

Consumers: `SkinSubtitles.vue` (`overlayStyle`), `SkinSubtitleStyleDialog.vue`.

## `vtt-words.ts`

Pure WebVTT payload parsing for karaoke rendering.

| Export | Behaviour |
| --- | --- |
| `TimedPiece` | `{ text, start }` |
| `KaraokeWord` | `{ text, future }` |
| `TAG` (internal) | Matches a timing tag `<hh:mm:ss.mmm>`/`<mm:ss.mmm>` (group 1) or any other tag to drop |
| `NAMED_ENTITIES` (internal) | `amp`, `lt`, `gt`, `quot`, `apos`, `nbsp`, `lrm`, `rlm` |
| `parseTime(stamp)` | `h*3600 + m*60 + s` from a colon-separated stamp |
| `decodeEntities(text)` | Numeric (`#x...`, `#...`) and named references; unknown names stay as written |
| `timedPieces(payload, cueStart)` | Splits at timing tags; text before the first tag starts at `cueStart`; other tags are removed; spaces are preserved because they separate words |
| `karaokeLines(pieces, now)` | Splits each piece on `\n` into lines; each word is `future` when its piece starts after `now`; drops lines with no visible text |

No DOM: `SkinSubtitles.vue` supplies the payload (`VTTCue.text`) and the current time.

## `videojs-choices.ts`

```ts
export function heightForStreamId(streams: StreamChoice[], id: string | null): number | null
```

The stream height the Video.js player should pin: `null` for `null` (auto), for an unknown
id and for a stream without a height, else the height when it is `> 0`. Used by
`VideoJsPlayer.syncQuality()`; the inverse mapping (`streamIdForHeight`) lives in that
component because it only needs the `streams` prop.
