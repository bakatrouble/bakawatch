# YouTube API modules

Files: `web/app/player/youtube.ts` (88 lines), `web/app/player/youtube-api.ts` (317).

Pure helpers and a thin typed wrapper over the official IFrame Player API. The components
that use them are documented in `youtube-player.md`.

## `youtube.ts`

URL detection, id extraction, and the player-state vocabulary.

```ts
export const YOUTUBE_PLAYER_STATE = {
    unstarted: -1, ended: 0, playing: 1, paused: 2, buffering: 3, cued: 5,
} as const;
```

Numbers match the IFrame Player API reference for `getPlayerState`.

| Export | Behaviour |
| --- | --- |
| `YOUTUBE_HOSTS` (internal) | `youtube.com`, `youtu.be`, `youtube-nocookie.com` |
| `ID_PATH_PREFIXES` (internal) | `embed`, `shorts`, `live`, `v` |
| `hostOf(rawUrl)` (internal) | Lower-cased hostname, `null` when the URL does not parse |
| `isYouTubeHost(host)` (internal) | Exact host or a subdomain of one of the three |
| `isYouTubeUrl(rawUrl)` | True for any of the three hosts and their subdomains, any path |
| `cleanId(candidate)` (internal) | Trimmed id matching `/^[A-Za-z0-9_-]{6,}$/`, else `null` |
| `extractYouTubeVideoId(rawUrl)` | Id from `youtu.be/<id>`, `/{embed,shorts,live,v}/<id>`, or `?v=<id>`; `null` for non-YouTube URLs and unusable ids |
| `YouTubeSyncEvent` | `'local-play' \| 'local-pause'` |
| `youtubeStateToSyncEvent(state)` | `playing` → `local-play`; `paused` and `ended` → `local-pause`; others → `null` |
| `isYouTubeBuffering(state)` | `state === buffering` |

Notes:

- `extractYouTubeVideoId` requires an absolute URL (`new URL(trimmed)` without a base), so a
  relative or bare id returns `null`. `hostOf` uses the same absolute parse.
- Ending media maps to `local-pause` (the room converges paused at the end, like a natural
  pause); buffering, cueing and unstarted map to presence state, not to sync events.
- `isYouTubeBuffering` is exported but `YoutubeIframePlayer.vue` compares the state directly
  (`state === YOUTUBE_PLAYER_STATE.buffering`).

Consumers: `RoomPlayer.vue` (`extractYouTubeVideoId`), `useRoomPlayerSync`-adjacent code
paths in `YoutubeIframePlayer.vue` (`YOUTUBE_PLAYER_STATE`,
`youtubeStateToSyncEvent`), `youtube-media-state.ts`.

## `youtube-api.ts`

Minimal typings for the parts of `YT.Player` the app uses, the once-per-page script
loader, and safe readers.

### Types

| Type | Contents |
| --- | --- |
| `YTPlayer` | `playVideo`, `pauseVideo`, `seekTo(seconds, allowSeekAhead)`, `getCurrentTime`, `getDuration`, `setPlaybackRate`, `getPlaybackRate`, `getAvailablePlaybackRates`, `getAvailableQualityLevels`, `getPlaybackQuality`, `setPlaybackQuality`, `setVolume`, `getVolume`, `mute`, `unMute`, `isMuted`, `getPlayerState`, `cueVideoById`, `getOptions(module?)`, `getOption(module, option)`, `setOption(module, option, value)`, `destroy` |
| `YTNamespace` | `Player` constructor: `(element, { videoId, playerVars, events })` |
| global `Window` additions | `YT?: YTNamespace & { PlayerState?: Record<string, number> }`, `onYouTubeIframeAPIReady?: () => void` |
| `PlayerClock` | `{ timeSec: number; rate: number }` |
| `CaptionTrackInfo` / `CaptionSnapshot` | `{ code, name }` / `{ tracks, selected }` |
| `QualityLevelInfo` / `QualitySnapshot` | `{ id, label }` / `{ levels, selected }` |

### Loader

```ts
const IFRAME_API_SRC = 'https://www.youtube.com/iframe_api';
let apiPromise: Promise<YTNamespace> | null = null;
export function loadYouTubeApi(): Promise<YTNamespace>
```

Behaviour:

1. `window.YT?.Player` already present → resolved promise.
2. An in-flight promise is shared.
3. Otherwise installs `window.onYouTubeIframeAPIReady` (chaining any previous handler),
   appends `<script src="https://www.youtube.com/iframe_api" async>` to `document.head`, and
   resolves with `window.YT` when the callback fires. A ready callback without
   `YT.Player` rejects and clears the cached promise; a script `onerror` does the same.

Side effects: one global callback assignment and one `<script>` tag per page (on success).
Consumers: `YoutubeIframePlayer.vue` only.

### Readers

Every reader returns a safe default instead of throwing when the player is null, the
provider is not ready, or the call throws.

| Reader | Returns |
| --- | --- |
| `readPlayerState(player)` | `getPlayerState()`, else `unstarted` |
| `readDuration(player)` | Finite positive duration in seconds, else `null` |
| `readClock(player)` | `{ timeSec: max(0, getCurrentTime()), rate: getPlaybackRate() or 1 }`, `null` when the time is non-finite |
| `readAvailableRates(player)` | Sorted copy of `getAvailablePlaybackRates()`, `null` when empty or unavailable |
| `readVolume(player)` | `{ volume: round to 0..100, muted }`, `null` on failure |
| `readCaptions(player)` | `{ tracks, selected }` from `getOptions()`/`getOption('captions', ...)`; empty when the `captions` module is absent |
| `readQualityLevels(player)` | `{ levels, selected }` from `getAvailableQualityLevels()` (drops non-strings, empty strings and `auto`), sorted best-first with labels; `selected` is `getPlaybackQuality()` or `null` |

`readCaptions` requires the captions module to be listed by `getOptions()`, keeps entries
with a string `languageCode`, and uses `languageName ?? languageCode` as the name. The
current track comes from `getOption('captions', 'track').languageCode`.

### Writers

| Writer | Behaviour |
| --- | --- |
| `setCaptionTrack(player, code)` | `setOption('captions', 'track', code === null ? {} : { languageCode: code })`; an empty object clears the track. Returns success |
| `setQualityLevel(player, id)` | `setPlaybackQuality(id ?? 'default')`; `default` is how automatic is requested (there is no callable `auto`). Returns success. Local only: YouTube items carry no server stream choices |

### Labels and ordering

| Export | Behaviour |
| --- | --- |
| `QUALITY_RANK` (internal) | `hd2160` 0 ... `tiny` 7 |
| `qualityLabelFor(id)` | `hd1080` → `1080p`; `large`/`medium`/`small`/`tiny` → 480/360/240/144p; `highres` → `High`; unknown ids unchanged |
| `sortQualityIds(ids)` | Best-first by rank; unknown ids keep input order at the end |

Consumers of `youtube-api.ts`: `YoutubeIframePlayer.vue` (`loadYouTubeApi`, `readClock`,
`readDuration`, `readPlayerState`), `youtube-media-bridge.ts` (`setCaptionTrack`,
`setQualityLevel`), `youtube-media-state.ts` (all readers).
