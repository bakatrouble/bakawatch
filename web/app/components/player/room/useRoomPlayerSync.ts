// Room player synchronisation: applying room:control actions to the Video.js
// handle, the echo guard that keeps a remote play or pause from bouncing back,
// the seek lockout and preview timers, and the snapshots the room polls.
import { onUnmounted } from 'vue';
import { mediaSnapshot, playerLog } from '../../../player/playerLog';
import type { LocalPlayback, PresenceSnapshot, SyncAction } from '../../../player/sync';
import { REMOTE_SEEK_LOCKOUT_MS } from '../../../player/sync';
import {
    logBufferEvent,
    logPlayerTransition,
    type PlayerTransition,
} from '../../../telemetry/events';
import { recordMediaSpan } from '../../../telemetry/media-span';
import type { VideoJsPlayerApi } from '../video/VideoJsPlayer.vue';
import type { RoomPlayerApi, RoomPlayerEcho, RoomPlayerEmits } from './room-player-types';

const SEEK_PREVIEW_THROTTLE_MS = 200;
// In-progress playback:seek reports (local-seek-progress): one per 250 ms
// (~4/s). A 10 s scrub is ~40 in-progress plus 1 final seek on release,
// inside the server's 60-cell playback:seek burst with its 10/s refill;
// the final report is never throttled, so release always lands. Keep in
// step with PLAYBACK_SEEK_CELLS/PERIOD in crates/ratelimit/src/room.rs.
const SEEK_PROGRESS_THROTTLE_MS = 250;
const SEEK_END_DEBOUNCE_MS = 250;

interface RoomPlayerSyncOptions {
    player: () => VideoJsPlayerApi | null;
    roomId: () => string | null;
    itemId: () => string | null;
    emit: RoomPlayerEmits;
}

export function useRoomPlayerSync(options: RoomPlayerSyncOptions) {
    // The play or pause this viewer just applied from the room. Its echo event (the
    // media element reporting the change) is not sent back; any other local play or
    // pause is sent, even right after a remote one.
    // One entry per remote play/pause applied and not yet seen as a media event: the
    // time it expires. A later remote action must not overwrite an earlier pending echo
    // (a play then a pause applied together would otherwise send the play back).
    const pendingEchoes: Record<RoomPlayerEcho, number[]> = { play: [], pause: [] };
    // Buffering/error state for the presence heartbeat (polled, not rendered).
    let buffering = false;
    let mediaError: string | null = null;
    // Live seek-preview: throttled while scrubbing, debounced on release.
    let lastPreviewSentAt = 0;
    let lastLocalSeekAt = 0;
    // Until this time, remote seek actions are held back: the room has not yet
    // seen the user's final seek position, so an older room position must not win.
    let seekGuardUntil = 0;
    // Set when a remote seek is applied, cleared by the `seeked` it causes.
    let remoteSeekPending = false;
    // Seeks made while the viewer holds the time slider; reported once, at release.
    let scrubSeekPending = false;
    let seekEndTimer: number | null = null;

    // Every player transition carries the page's room slug.
    function logTransition(
        transition: PlayerTransition,
        timeSec: number,
        mediaErrorCode?: number,
    ): void {
        const roomId = options.roomId() ?? undefined;
        logPlayerTransition(transition, timeSec, mediaErrorCode, roomId);
        if (transition === 'error') {
            recordMediaSpan(
                'player.media-error',
                {
                    'media.error-code': mediaErrorCode ?? 0,
                    'player.time-sec': Math.round(timeSec),
                    ...(roomId !== undefined ? { 'room.id': roomId } : {}),
                },
                true,
            );
        }
    }

    // True (and consumed) when a local play/pause event is the echo of a remote one.
    function takeEcho(kind: RoomPlayerEcho): boolean {
        const now = Date.now();
        const live = pendingEchoes[kind].filter((until) => until > now);
        const echo = live.length > 0;
        live.shift();
        pendingEchoes[kind] = live;
        return echo;
    }

    // Marks the next play/pause of this kind as the echo of a local action.
    function markEcho(kind: RoomPlayerEcho): void {
        pendingEchoes[kind].push(Date.now() + REMOTE_SEEK_LOCKOUT_MS);
    }

    function mediaElement(): HTMLVideoElement | null {
        return options.player()?.getMediaElement() ?? null;
    }

    function readTimeSec(): number {
        return options.player()?.currentTimeSec() ?? 0;
    }

    // The `seeked` of a remote seek was expected: consume it so it is not
    // reported back as the viewer's own seek.
    function consumeRemoteSeek(): boolean {
        if (!remoteSeekPending) {
            return false;
        }
        remoteSeekPending = false;
        return true;
    }

    function isRemoteSeekPending(): boolean {
        return remoteSeekPending;
    }

    // Holds remote seeks back until the room has the viewer's final position.
    function guardSeeks(): void {
        seekGuardUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
    }

    function isScrubSeekPending(): boolean {
        return scrubSeekPending;
    }

    function markScrubSeek(): void {
        scrubSeekPending = true;
    }

    function clearScrubSeek(): void {
        scrubSeekPending = false;
    }

    // Reports an in-progress seek at most once per throttle window.
    function takeSeekProgressSlot(now: number): boolean {
        if (now - lastLocalSeekAt < SEEK_PROGRESS_THROTTLE_MS) {
            return false;
        }
        lastLocalSeekAt = now;
        return true;
    }

    // Sends a seek preview at most once per throttle window.
    function takeSeekPreviewSlot(now: number): boolean {
        if (now - lastPreviewSentAt < SEEK_PREVIEW_THROTTLE_MS) {
            return false;
        }
        lastPreviewSentAt = now;
        return true;
    }

    function scheduleSeekEnd(): void {
        if (seekEndTimer !== null) {
            window.clearTimeout(seekEndTimer);
        }
        seekEndTimer = window.setTimeout(() => {
            seekEndTimer = null;
            lastPreviewSentAt = 0;
            options.emit('seek-preview', false, null);
        }, SEEK_END_DEBOUNCE_MS);
    }

    function isBuffering(): boolean {
        return buffering;
    }

    function setBuffering(value: boolean): void {
        buffering = value;
    }

    function getMediaError(): string | null {
        return mediaError;
    }

    function setMediaError(value: string | null): void {
        mediaError = value;
    }

    // A stall in playback (waiting or stalled): one buffer event per stall.
    function noteStall(): void {
        if (!buffering) {
            logTransition('loading-start', readTimeSec());
            logBufferEvent(options.itemId(), options.roomId() ?? undefined);
        }
        buffering = true;
        options.emit('presence-change');
    }

    function describeError(): string {
        const error = mediaElement()?.error ?? null;
        if (!error) {
            return 'playback error';
        }
        return typeof error.message === 'string' && error.message !== ''
            ? error.message
            : `code ${error.code}`;
    }

    function applyToHandle(handle: VideoJsPlayerApi, actions: SyncAction[]): void {
        for (const action of actions) {
            // A seek already in progress (the user's, or a previous remote one)
            // wins: a stale room position must not restart it.
            if (action.kind === 'seek' && mediaElementOf(handle)?.seeking === true) {
                continue;
            }
            // Just after the user's final seek, the room may still hold the old
            // position; hold the remote seek back until the room has the new one.
            if (action.kind === 'seek' && Date.now() < seekGuardUntil) {
                continue;
            }
            playerLog('remote', action.kind, {
                action: { ...action },
                lockoutMs: REMOTE_SEEK_LOCKOUT_MS,
                ...mediaSnapshot(mediaElementOf(handle)),
            });
            try {
                if (action.kind === 'play' || action.kind === 'pause') {
                    // Only a real change of state raises a media event to suppress; a
                    // play on a playing element (or a pause on a paused one) raises none.
                    const media = mediaElementOf(handle);
                    if (media === null || media.paused !== (action.kind === 'pause')) {
                        markEcho(action.kind);
                    }
                }
                if (action.kind === 'play') {
                    handle.play();
                } else if (action.kind === 'pause') {
                    handle.pause();
                } else if (action.kind === 'seek') {
                    // A remote seek that will really move the playhead: its `seeked`
                    // must not be reported back as the viewer's own seek.
                    const media = mediaElementOf(handle);
                    if (media && Math.abs(media.currentTime - action.targetSec) > 0.05) {
                        remoteSeekPending = true;
                    }
                    handle.seek(action.targetSec);
                } else {
                    handle.setPlaybackRate(action.rate);
                }
            } catch {
                // Provider mid-rebuild; the next room:control tick retries.
            }
        }
    }

    function localStateOf(handle: VideoJsPlayerApi): LocalPlayback | null {
        const time = handle.currentTimeSec();
        if (!Number.isFinite(time)) {
            return null;
        }
        const media = mediaElementOf(handle);
        const duration = media?.duration;
        return {
            paused: handle.paused(),
            currentTimeSec: time,
            playbackRate: handle.playbackRateValue(),
            ended: media?.ended ?? false,
            durationSec:
                typeof duration === 'number' && Number.isFinite(duration) && duration > 0
                    ? duration
                    : null,
            buffering,
        };
    }

    function presenceStateOf(handle: VideoJsPlayerApi): PresenceSnapshot | null {
        const time = handle.currentTimeSec();
        if (!Number.isFinite(time)) {
            return null;
        }
        return {
            paused: handle.paused(),
            loading: buffering,
            error: mediaError,
            currentTimeMs: Math.max(0, Math.round(time * 1000)),
        };
    }

    function mediaElementOf(handle: VideoJsPlayerApi): HTMLVideoElement | null {
        const media = handle.getMediaElement();
        return media instanceof HTMLVideoElement ? media : null;
    }

    // The Video.js child exposed as the room player API.
    function videoJsApi(handle: VideoJsPlayerApi): RoomPlayerApi {
        return {
            applyActions: (actions: SyncAction[]) => applyToHandle(handle, actions),
            getLocalState: () => localStateOf(handle),
            getPresenceState: () => presenceStateOf(handle),
            getMediaElement: () => mediaElementOf(handle),
        };
    }

    onUnmounted(() => {
        if (seekEndTimer !== null) {
            window.clearTimeout(seekEndTimer);
            seekEndTimer = null;
        }
    });

    return {
        logTransition,
        takeEcho,
        markEcho,
        mediaElement,
        readTimeSec,
        consumeRemoteSeek,
        isRemoteSeekPending,
        guardSeeks,
        isScrubSeekPending,
        markScrubSeek,
        clearScrubSeek,
        takeSeekProgressSlot,
        takeSeekPreviewSlot,
        scheduleSeekEnd,
        isBuffering,
        setBuffering,
        getMediaError,
        setMediaError,
        noteStall,
        describeError,
        videoJsApi,
    };
}

export type RoomPlayerSync = ReturnType<typeof useRoomPlayerSync>;
