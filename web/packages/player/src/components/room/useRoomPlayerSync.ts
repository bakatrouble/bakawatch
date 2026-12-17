// Room player synchronisation: applying room:control actions to the Video.js
// handle, the echo guard that keeps a remote play or pause from bouncing back,
// the seek lockout and preview timers, and the snapshots the room polls.

import {
    type PlayerTransition,
    logBufferEvent,
    logPlayerTransition,
} from '@bakawatch/shared/telemetry/events.ts';
import { recordMediaSpan } from '@bakawatch/shared/telemetry/media-span.ts';
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { onUnmounted } from 'vue';

import { mediaSnapshot, playerLog } from '../../playerLog';
import {
    type LocalPlayback,
    type PresenceSnapshot,
    type SyncAction,
    REMOTE_SEEK_LOCKOUT_MS,
} from '../../sync';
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

function mediaElementOf(handle: VideoJsPlayerApi): HTMLVideoElement | null {
    const media = handle.getMediaElement();
    return media instanceof HTMLVideoElement ? media : null;
}

class RoomSync {
    private readonly options: RoomPlayerSyncOptions;
    // The play or pause this viewer just applied from the room. Its echo event (the
    // media element reporting the change) is not sent back; any other local play or
    // pause is sent, even right after a remote one.
    // One entry per remote play/pause applied and not yet seen as a media event: the
    // time it expires. A later remote action must not overwrite an earlier pending echo
    // (a play then a pause applied together would otherwise send the play back).
    private pendingEchoes: Record<RoomPlayerEcho, number[]> = { pause: [], play: [] };
    // Buffering/error state for the presence heartbeat (polled, not rendered).
    private buffering = false;
    private mediaError: string | null = null;
    // Live seek-preview: throttled while scrubbing, debounced on release.
    private lastPreviewSentAt = 0;
    private lastLocalSeekAt = 0;
    // Until this time, remote seek actions are held back: the room has not yet
    // seen the user's final seek position, so an older room position must not win.
    private seekGuardUntil = 0;
    // Set when a remote seek is applied, cleared by the `seeked` it causes.
    private remoteSeekPending = false;
    // Seeks made while the viewer holds the time slider; reported once, at release.
    private scrubSeekPending = false;
    private seekEndTimer: number | null = null;

    constructor(options: RoomPlayerSyncOptions) {
        this.options = options;
        onUnmounted(() => {
            if (this.seekEndTimer !== null) {
                window.clearTimeout(this.seekEndTimer);
                this.seekEndTimer = null;
            }
        });
    }

    // Every player transition carries the page's room slug.
    logTransition(transition: PlayerTransition, timeSec: number, mediaErrorCode?: number): void {
        const roomId = this.options.roomId() ?? undefined;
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
    takeEcho(kind: RoomPlayerEcho): boolean {
        const now = Date.now();
        const live = this.pendingEchoes[kind].filter((until) => until > now);
        const echo = live.length > 0;
        live.shift();
        this.pendingEchoes[kind] = live;
        return echo;
    }

    // Marks the next play/pause of this kind as the echo of a local action.
    markEcho(kind: RoomPlayerEcho): void {
        this.pendingEchoes[kind].push(Date.now() + REMOTE_SEEK_LOCKOUT_MS);
    }

    mediaElement(): HTMLVideoElement | null {
        return this.options.player()?.getMediaElement() ?? null;
    }

    readTimeSec(): number {
        return this.options.player()?.currentTimeSec() ?? 0;
    }

    // The `seeked` of a remote seek was expected: consume it so it is not
    // reported back as the viewer's own seek.
    consumeRemoteSeek(): boolean {
        if (!this.remoteSeekPending) {
            return false;
        }
        this.remoteSeekPending = false;
        return true;
    }

    isRemoteSeekPending(): boolean {
        return this.remoteSeekPending;
    }

    // Holds remote seeks back until the room has the viewer's final position.
    guardSeeks(): void {
        this.seekGuardUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
    }

    isScrubSeekPending(): boolean {
        return this.scrubSeekPending;
    }

    markScrubSeek(): void {
        this.scrubSeekPending = true;
    }

    clearScrubSeek(): void {
        this.scrubSeekPending = false;
    }

    // Reports an in-progress seek at most once per throttle window.
    takeSeekProgressSlot(now: number): boolean {
        if (now - this.lastLocalSeekAt < SEEK_PROGRESS_THROTTLE_MS) {
            return false;
        }
        this.lastLocalSeekAt = now;
        return true;
    }

    // Sends a seek preview at most once per throttle window.
    takeSeekPreviewSlot(now: number): boolean {
        if (now - this.lastPreviewSentAt < SEEK_PREVIEW_THROTTLE_MS) {
            return false;
        }
        this.lastPreviewSentAt = now;
        return true;
    }

    scheduleSeekEnd(): void {
        if (this.seekEndTimer !== null) {
            window.clearTimeout(this.seekEndTimer);
        }
        this.seekEndTimer = window.setTimeout(() => {
            this.seekEndTimer = null;
            this.lastPreviewSentAt = 0;
            this.options.emit('seek-preview', false, null);
        }, SEEK_END_DEBOUNCE_MS);
    }

    isBuffering(): boolean {
        return this.buffering;
    }

    setBuffering(value: boolean): void {
        this.buffering = value;
    }

    getMediaError(): string | null {
        return this.mediaError;
    }

    setMediaError(value: string | null): void {
        this.mediaError = value;
    }

    // A stall in playback (waiting or stalled): one buffer event per stall.
    noteStall(): void {
        if (!this.buffering) {
            this.logTransition('loading-start', this.readTimeSec());
            logBufferEvent(this.options.itemId(), this.options.roomId() ?? undefined);
        }
        this.buffering = true;
        this.options.emit('presence-change');
    }

    describeError(): string {
        const error = this.mediaElement()?.error ?? null;
        if (!error) {
            return 'playback error';
        }
        return typeof error.message === 'string' && error.message !== ''
            ? error.message
            : `code ${error.code}`;
    }

    applyToHandle(handle: VideoJsPlayerApi, actions: SyncAction[]): void {
        for (const action of actions) {
            this.applyAction(handle, action);
        }
    }

    localStateOf(handle: VideoJsPlayerApi): LocalPlayback | null {
        const time = handle.currentTimeSec();
        if (!Number.isFinite(time)) {
            return null;
        }
        const media = mediaElementOf(handle);
        const duration = media?.duration;
        return {
            buffering: this.buffering,
            currentTimeSec: time,
            durationSec:
                typeof duration === 'number' && Number.isFinite(duration) && duration > 0
                    ? duration
                    : null,
            ended: media?.ended ?? false,
            paused: handle.paused(),
            playbackRate: handle.playbackRateValue(),
        };
    }

    presenceStateOf(handle: VideoJsPlayerApi): PresenceSnapshot | null {
        const time = handle.currentTimeSec();
        if (!Number.isFinite(time)) {
            return null;
        }
        return {
            currentTimeMs: Math.max(0, Math.round(time * 1000)),
            error: this.mediaError,
            loading: this.buffering,
            paused: handle.paused(),
        };
    }

    // The Video.js child exposed as the room player API.
    videoJsApi(handle: VideoJsPlayerApi): RoomPlayerApi {
        return {
            applyActions: (actions: SyncAction[]) => this.applyToHandle(handle, actions),
            getLocalState: () => this.localStateOf(handle),
            getMediaElement: () => mediaElementOf(handle),
            getPresenceState: () => this.presenceStateOf(handle),
        };
    }

    private applyAction(handle: VideoJsPlayerApi, action: SyncAction): void {
        // A seek already in progress (the user's, or a previous remote one)
        // wins: a stale room position must not restart it.
        if (action.kind === 'seek' && mediaElementOf(handle)?.seeking === true) {
            return;
        }
        // Just after the user's final seek, the room may still hold the old
        // position; hold the remote seek back until the room has the new one.
        if (action.kind === 'seek' && Date.now() < this.seekGuardUntil) {
            return;
        }
        playerLog('remote', action.kind, {
            action: { ...action },
            lockoutMs: REMOTE_SEEK_LOCKOUT_MS,
            ...mediaSnapshot(mediaElementOf(handle)),
        });
        // Provider mid-rebuild; the next room:control tick retries.
        guarded(
            'useRoomPlayerSync.getPresenceState:',
            () => {
                this.applyActionToHandle(handle, action);
            },
            undefined,
        );
    }

    private applyActionToHandle(handle: VideoJsPlayerApi, action: SyncAction): void {
        this.markEchoIfRealChange(handle, action.kind);
        if (action.kind === 'play') {
            handle.play();
        } else if (action.kind === 'pause') {
            handle.pause();
        } else if (action.kind === 'seek') {
            this.applySeek(handle, action.targetSec);
        } else {
            handle.setPlaybackRate(action.rate);
        }
    }

    // Only a real change of state raises a media event to suppress; a
    // play on a playing element (or a pause on a paused one) raises none.
    private markEchoIfRealChange(handle: VideoJsPlayerApi, kind: SyncAction['kind']): void {
        if (kind === 'play' || kind === 'pause') {
            const media = mediaElementOf(handle);
            if (media === null || media.paused !== (kind === 'pause')) {
                this.markEcho(kind);
            }
        }
    }

    private applySeek(handle: VideoJsPlayerApi, targetSec: number): void {
        // A remote seek that will really move the playhead: its `seeked`
        // must not be reported back as the viewer's own seek.
        const media = mediaElementOf(handle);
        if (media && Math.abs(media.currentTime - targetSec) > 0.05) {
            this.remoteSeekPending = true;
        }
        handle.seek(targetSec);
    }
}

export function useRoomPlayerSync(options: RoomPlayerSyncOptions) {
    return new RoomSync(options);
}

export type RoomPlayerSync = ReturnType<typeof useRoomPlayerSync>;
