# Web player architecture

The player is the Vue side of room playback: two provider wrappers (Video.js v10 for
HLS/progressive sources, the YouTube IFrame API for YouTube items), one shared control
skin, and a set of pure modules under `web/src/player/` that decide what to correct when
the local playhead drifts from the room clock.

Everything here is client-side. Room state arrives as WebSocket frames; the player only
classifies local media events, emits them upward, and applies the corrections the room
page computed with `decideSyncAction`.

## Documentation index

| File | Covers |
| --- | --- |
| [room-player.md](room-player.md) | `RoomPlayer.vue`, `RoomPointerLayer.vue`, `room/room-player-types.ts`; provider selection; exposed API |
| [room-sync.md](room-sync.md) | `room/useRoomPlayerSync.ts`, `room/useRoomPlayerMediaEvents.ts`; echo guard, seek lockout, scrub handling |
| [videojs-player.md](videojs-player.md) | `video/VideoJsPlayer.vue`, `video/useVideoSource.ts`, `video/useVideoJsControls.ts`, `video/video-source.ts` |
| [youtube-player.md](youtube-player.md) | `YoutubeIframePlayer.vue`, `youtube/youtube-media.ts`, `youtube/youtube-media-bridge.ts`, `youtube/youtube-media-state.ts`, `youtube/youtube-media-lists.ts` |
| [skin-root.md](skin-root.md) | `skin/VideoSkin.vue`, `skin/SkinFeedback.vue`, `skin/SkinIndicator.vue`, `skin/useSkinFeedback.ts`, `skin/useSkinShortcuts.ts`, `skin/useSkinGestures.ts` |
| [skin-controls.md](skin-controls.md) | Control bar, play button, centre controls, time slider, time display, volume, captions button, sponsor skip, top controls |
| [skin-menus.md](skin-menus.md) | `skin/SkinSettingsMenu.vue`, `skin/useSettingsState.ts`, `skin/SkinTrackMenu.vue`, `skin/SkinRadioList.vue` |
| [skin-shared.md](skin-shared.md) | `skin/SkinIcon.ts`, `skin/SkinTooltip.vue`, `skin/fitInsidePlayer.ts`, `skin/usePopupSize.ts` |
| [skin-overlays.md](skin-overlays.md) | `skin/SkinOverlays.vue`, `skin/SkinSubtitles.vue`, `skin/SkinSubtitleStyleDialog.vue` |
| [player-sync.md](player-sync.md) | `player/sync.ts`, `player/playback-sync.ts`, `player/server-clock.ts`, `player/scrubbing.ts`, `player/advance.ts`, `player/buffering-wait.ts` |
| [player-media.md](player-media.md) | `player/media-choices.ts`, `player/caption-selection.ts`, `player/caption-choices.ts`, `player/audio-choices.ts`, `player/auto-tracks.ts`, `player/track-filter.ts`, `player/subtitle-style.ts`, `player/vtt-words.ts`, `player/videojs-choices.ts` |
| [player-timeline.md](player-timeline.md) | `player/chapters.ts`, `player/sponsorblock.ts`, `player/cursor-point.ts` |
| [player-runtime.md](player-runtime.md) | `player/playerLog.ts`, `player/autoplay-signal.ts`, `player/automatic-mute.ts`, `player/playback-rights.ts` |
| [player-youtube.md](player-youtube.md) | `player/youtube.ts`, `player/youtube-api.ts` |

## Layers

```mermaid
flowchart LR
    subgraph Page["Room page / Embed page / Player page"]
        RP["RoomPlayer.vue"]
        Store["stores/room.ts applyToPlayer"]
    end
    subgraph Providers["Provider wrappers"]
        VJS["VideoJsPlayer.vue"]
        YT["YoutubeIframePlayer.vue"]
    end
    subgraph Skin["Shared skin"]
        VS["VideoSkin.vue"]
        CTL["skin controls"]
    end
    subgraph PlayerMods["web/src/player pure modules"]
        SYNC["sync.ts"]
        PS["playback-sync.ts"]
        CLK["server-clock.ts"]
        MED["media-choices.ts"]
        TL["chapters.ts, sponsorblock.ts, cursor-point.ts"]
    end
    RP --> VJS
    RP --> YT
    VJS --> VS
    YT --> VS
    VS --> CTL
    RP --> SYNC
    Store --> SYNC
    SYNC --> PS
    Store --> CLK
    RP --> MED
    RP --> TL
```

`stores/room.ts` (`onControl` → `applyToPlayer`) calls
`decideSyncAction(local, room, serverNowEstimateMs(), getLastRttMs())` and hands the
resulting `SyncAction[]` to `RoomPlayer.vue`'s exposed `applyActions`. The player never
sends room mutations itself: it emits `local-*` events, and the page's
`useRoomPlayback` sender turns them into `playback:*` frames.

## The two interfaces every provider implements

Both providers expose the same handle (`RoomPlayerApi`):

| Member | Meaning |
| --- | --- |
| `applyActions(actions)` | Apply `play`, `pause`, `seek`, `set-rate` corrections |
| `getLocalState()` | `LocalPlayback` for `decideSyncAction` |
| `getPresenceState()` | `PresenceSnapshot` for the presence heartbeat |
| `getMediaElement()` | The `HTMLVideoElement` when one exists, else `null` |

The Video.js path also exposes `VideoJsPlayerApi` (play/pause/seek/rate primitives plus
`getVolumeTarget`); `useRoomPlayerSync` adapts that handle to `RoomPlayerApi` with
`videoJsApi`.

## Constants that define the timing

| Constant | Value | Defined in |
| --- | --- | --- |
| `REMOTE_SEEK_LOCKOUT_MS` | 750 ms | `web/src/player/sync.ts` |
| `SEEK_PREVIEW_THROTTLE_MS` | 200 ms | `room/useRoomPlayerSync.ts`, `composables/useSeekPreview.ts` |
| `SEEK_PROGRESS_THROTTLE_MS` | 250 ms | `room/useRoomPlayerSync.ts`, `YoutubeIframePlayer.vue` |
| `SEEK_END_DEBOUNCE_MS` | 250 ms | `room/useRoomPlayerSync.ts`, `composables/useSeekPreview.ts` |
| YouTube `POLL_MS` | 500 ms | `YoutubeIframePlayer.vue` |
| `DRIFT_THRESHOLD_SEC` | 0.8 s | `web/src/player/playback-sync.ts` |
| `CATCH_UP_MAX_SEC` | 3.0 s | `web/src/player/playback-sync.ts` |
| `CATCH_UP_CLEAR_SEC` | 0.35 s | `web/src/player/playback-sync.ts` |
| `CURSOR_POINT_SEND_INTERVAL_MS` | 50 ms | `web/src/player/cursor-point.ts` |

## Conventions used in these docs

- "Store" means the Video.js v10 player store (`VideoPlayerStore` from `@videojs/html`),
  obtained by `findPlayerStore()` from `skin/usePlayerSkin.ts`.
- "Room clock" means the `RoomPlayback` parsed from a `room:control` frame by
  `toRoomPlayback` in `web/src/player/sync.ts`.
- "Echo" means the local `play`/`pause`/`seeked` event caused by applying a remote
  action; it must not be reported back to the room.
