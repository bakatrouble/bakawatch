// YouTube IFrame player: official IFrame Player API instead of the proxy/HLS path. // // The
provider surface is exposed to the shared skin (skin/VideoSkin.vue) through a youtube-media //
adapter: the video-player store reads currentTime/duration/paused/volume/muted/playbackRate/ //
readyState/quality/captions off the adapter and drives it back through the controller below, so //
the YouTube path renders the same skin as the HTML video path. Room sync (local-* emits, //
applyActions, suppressUntil, drift correction via getLocalState) is unchanged; only the // control
bar moved into the skin.
<script setup lang="ts">
import '@videojs/html/video/player';
import { type PlayerTransition, logPlayerTransition } from '@bakawatch/shared/telemetry/events.ts';
import { useIntervalFn } from '@vueuse/core';
import { onMounted, onUnmounted, ref, watch } from 'vue';

import { usePlayerVolume } from '../composables/usePlayerVolume';
import { useSeekPreview } from '../composables/useSeekPreview';
import { scrubbing } from '../scrubbing';
import {
    type LocalPlayback,
    type PresenceSnapshot,
    type SyncAction,
    REMOTE_SEEK_LOCKOUT_MS,
} from '../sync';
import { YOUTUBE_PLAYER_STATE, youtubeStateToSyncEvent } from '../youtube';
import {
    type YTPlayer,
    loadYouTubeApi,
    readClock,
    readDuration,
    readPlayerState,
    readVideoTitle,
} from '../youtube-api';
import CustomVideoSkin from './skin/VideoSkin.vue';
import type { YoutubeMediaElement } from './youtube/youtube-media';
import { createYoutubeMediaBridge } from './youtube/youtube-media-bridge';
import { type YoutubeMediaError, snapshotFromPlayer } from './youtube/youtube-media-state';
import './youtube/youtube-media';

const {
    advanceOnEnded: advanceOnEndedProp,
    playbackRate,
    remoteSeeker: remoteSeekerProp,
    roomId: roomIdProp,
    videoId,
} = defineProps<{
    videoId: string;
    playbackRate: number;
    remoteSeeker?: string | null;
    // Queue advance: the current item's id when a next item
    // exists, else null. Ended media emits `local-ended` with this id
    // instead of the seek+pause stop.
    advanceOnEnded?: string | null;
    // Room slug attached to player.transition telemetry.
    roomId?: string | null;
}>();

const emit = defineEmits<{
    (e: 'ready' | 'local-play' | 'local-pause' | 'presence-change'): void;
    (e: 'local-seek' | 'local-seek-progress' | 'item-duration', value: number): void;
    (e: 'local-ended' | 'item-error' | 'item-title', value: string): void;
    (e: 'seek-preview', active: boolean, targetMs: number | null): void;
}>();

const mountRef = ref<HTMLDivElement | null>(null);
const mediaRef = ref<YoutubeMediaElement | null>(null);
// The device's saved volume and mute, applied when the player is ready.
const volume = usePlayerVolume(() => mediaRef.value);
let player: YTPlayer | null = null;
let suppressUntil = 0;
// The play or pause this viewer just applied from the room: its echo state
// change is not sent back. Other local play/pause changes are sent at once.
let echoKind: 'play' | 'pause' | null = null;
let echoUntil = 0;
function takeEcho(kind: 'play' | 'pause'): boolean {
    const echo = echoKind === kind && Date.now() < echoUntil;
    echoKind = null;
    return echo;
}
let buffering = false;
let mediaError: string | null = null;
// A scrub in progress whose final position still needs its local-seek.
let scrubSeekPending = false;
let lastProgressAt = 0;
const SEEK_PROGRESS_THROTTLE_MS = 250;

// Every player transition carries the parent player's room slug.
function logTransition(
    transition: PlayerTransition,
    timeSec: number,
    mediaErrorCode?: number,
): void {
    logPlayerTransition(transition, timeSec, mediaErrorCode, roomIdProp ?? undefined);
}

const POLL_MS = 500;
// Polled only while mounted: same start point (onMounted) and first tick
// (500 ms later) as the previous setInterval.
const { pause: pausePoll, resume: resumePoll } = useIntervalFn(pollPlayer, POLL_MS, {
    immediate: false,
});
const {
    onScrub: onScrubPreview,
    scheduleSeekEnd,
    dispose: disposeSeekPreview,
} = useSeekPreview((active, target) => emit('seek-preview', active, target));

function toMediaError(): YoutubeMediaError | null {
    return mediaError === null ? null : { code: 0, message: mediaError };
}

// Store writes arrive through the adapter controller (bridge); room sync
// stays here.
const { controller, syncMedia, cueVideo, applyRoomRate } = createYoutubeMediaBridge({
    clearMediaError: () => {
        mediaError = null;
    },
    commitSeek: (targetSec: number) => onSeekCommit(targetSec),
    getMedia: () => mediaRef.value,
    getMediaError: () => toMediaError(),
    getPlaybackRate: () => playbackRate,
    getPlayer: () => player,
    getVideoId: () => videoId,
    markRemoteAction: () => {
        suppressUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
    },
    pause: () => setPlaying(false),
    play: () => setPlaying(true),
});

function pollPlayer(): void {
    if (!player) {
        return;
    }
    const clock = readClock(player);
    if (clock) {
        currentSec.value = clock.timeSec;
    }
    syncMedia();
    if (scrubbing.value) {
        onScrubPreview(mediaRef.value?.currentTime ?? currentSec.value);
    }
}

// Playhead for the ended/stop emits and telemetry (the adapter carries
// its own copy for the skin).
const currentSec = ref(0);

function emitEndOrStop(syncEvent: 'local-play' | 'local-pause', ended: boolean): void {
    const kind = syncEvent === 'local-play' ? 'play' : 'pause';
    const echo = takeEcho(kind);
    if (ended) {
        emit('local-seek', Math.max(0, currentSec.value));
    }
    if (ended || !echo) {
        if (syncEvent === 'local-play') {
            emit('local-play');
        } else {
            emit('local-pause');
        }
    }
}

function applyStateEvent(syncEvent: 'local-play' | 'local-pause', ended: boolean): void {
    // Ended media bypasses the lockout. With a next item queued the room
    // advances instead of stopping: `local-ended` replaces the end seek
    // plus pause; otherwise the end goes first so the room stops.
    if (ended && advanceOnEndedProp) {
        emit('local-ended', advanceOnEndedProp);
    } else {
        emitEndOrStop(syncEvent, ended);
    }
}

function finishStateChange(syncEvent: 'local-play' | 'local-pause' | null): void {
    if (syncEvent !== null) {
        logTransition(syncEvent === 'local-play' ? 'play' : 'pause', currentSec.value);
    }
    emit('presence-change');
    syncMedia();
}

function onStateChange(data: unknown): void {
    const state = typeof data === 'number' ? data : YOUTUBE_PLAYER_STATE.unstarted;
    const ended = state === YOUTUBE_PLAYER_STATE.ended;
    buffering = state === YOUTUBE_PLAYER_STATE.buffering;
    const syncEvent = youtubeStateToSyncEvent(state);
    if (syncEvent !== null) {
        applyStateEvent(syncEvent, ended);
    }
    finishStateChange(syncEvent);
}

function reportScrubProgress(target: number): void {
    // One report per move would flood the room; throttle the
    // in-progress frames and report the final position on release,
    // like the HTML path.
    scrubSeekPending = true;
    const now = Date.now();
    if (now - lastProgressAt >= SEEK_PROGRESS_THROTTLE_MS) {
        lastProgressAt = now;
        emit('local-seek-progress', target);
    }
}

function seekPlayerTo(target: number): boolean {
    if (!player) {
        return false;
    }
    try {
        player.seekTo(target, true);
    } catch (error) {
        console.error('YoutubeIframePlayer.seekPlayerTo:', error);
        return false;
    }
    return true;
}

function finishSeek(): void {
    emit('presence-change');
    scheduleSeekEnd();
}

function onSeekCommit(targetSec: number): void {
    const target = Math.max(0, targetSec);
    if (!seekPlayerTo(target)) {
        return;
    }
    currentSec.value = target;
    if (scrubbing.value) {
        reportScrubProgress(target);
    } else if (Date.now() >= suppressUntil) {
        emit('local-seek', target);
    }
    finishSeek();
}

function setPlaying(want: boolean): void {
    try {
        if (want) {
            player?.playVideo();
        } else {
            player?.pauseVideo();
        }
    } catch (error) {
        console.error('YoutubeIframePlayer.setPlaying:', error);
        // Provider mid-rebuild; the next room:control tick retries.
    }
}

function markEcho(action: SyncAction): void {
    if (action.kind === 'play' || action.kind === 'pause') {
        echoKind = action.kind;
        echoUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
    }
}

function applyAction(action: SyncAction): void {
    markEcho(action);
    if (action.kind === 'play') {
        player?.playVideo();
    } else if (action.kind === 'pause') {
        player?.pauseVideo();
    } else if (action.kind === 'seek') {
        player?.seekTo(Math.max(0, action.targetSec), true);
    } else if (action.kind === 'set-rate') {
        player?.setPlaybackRate(action.rate);
    }
}

function applyActions(actions: SyncAction[]): void {
    if (!player) {
        return;
    }
    suppressUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
    for (const action of actions) {
        try {
            applyAction(action);
        } catch (error) {
            console.error('YoutubeIframePlayer.applyActions:', error);
            // Provider mid-rebuild; the next room:control tick retries.
        }
    }
}

function getLocalState(): LocalPlayback | null {
    const clock = readClock(player);
    if (!clock) {
        return null;
    }
    const state = readPlayerState(player);
    return {
        buffering,
        currentTimeSec: clock.timeSec,
        durationSec: readDuration(player),
        ended: state === YOUTUBE_PLAYER_STATE.ended,
        paused: state !== YOUTUBE_PLAYER_STATE.playing,
        playbackRate: clock.rate,
    };
}

function getPresenceState(): PresenceSnapshot | null {
    const clock = readClock(player);
    if (!clock) {
        return null;
    }
    return {
        currentTimeMs: Math.max(0, Math.round(clock.timeSec * 1000)),
        error: mediaError,
        loading: buffering,
        paused: readPlayerState(player) !== YOUTUBE_PLAYER_STATE.playing,
    };
}

function getMediaElement(): HTMLVideoElement | null {
    return null;
}

// The scrub ends: report the final position once, if the scrub moved it.
// Not gated by the remote lockout: remote seeks are marked when applied,
// so this is always the viewer's own seek and must reach the room.
watch(scrubbing, (active) => {
    if (!active) {
        if (scrubSeekPending) {
            scrubSeekPending = false;
            emit('local-seek', Math.max(0, mediaRef.value?.currentTime ?? currentSec.value));
        }
        scheduleSeekEnd();
    }
});

watch(
    () => videoId,
    (next, prev) => {
        if (next === prev || next === '') {
            return;
        }
        if (mediaRef.value) {
            mediaRef.value.videoId = next;
        } else {
            cueVideo(next);
        }
    },
);

onMounted(() => {
    resumePoll();
    if (mediaRef.value) {
        mediaRef.value.controller = controller;
        // Seed the adapter with the source before the provider loads so
        // the skin shows loadstart rather than an empty pipeline.
        mediaRef.value.pushSnapshot(snapshotFromPlayer(null, videoId, null));
    }
    if (!mountRef.value) {
        return;
    }
    void loadYouTubeApi()
        .then((api) => {
            if (!mountRef.value) {
                return;
            }
            player = new api.Player(mountRef.value, {
                events: {
                    onApiChange: () => syncMedia(),
                    onError: (event) => {
                        buffering = false;
                        mediaError =
                            typeof event.data === 'number'
                                ? `youtube error ${event.data}`
                                : 'youtube error';
                        logTransition('error', currentSec.value, 0);
                        emit('item-error', mediaError);
                        emit('presence-change');
                        syncMedia();
                    },
                    onPlaybackRateChange: () => syncMedia(),
                    onReady: () => {
                        applyRoomRate();
                        pollPlayer();
                        volume.apply();
                        emit('ready');
                        // Item write-backs: the duration and title the API knows.
                        const secs = readDuration(player);
                        const title = readVideoTitle(player);
                        if (secs !== null) {
                            emit('item-duration', secs);
                        }
                        if (title !== null) {
                            emit('item-title', title);
                        }
                    },
                    onStateChange: (event) => onStateChange(event.data),
                },
                // Chromeless (controls=0; the skin covers the standard features);
                // modestbranding is deprecated (no effect, left unset); origin is the
                // documented anti-hijack measure; rel=0 keeps endscreens on-channel.
                playerVars: {
                    controls: 0,
                    origin: window.location.origin,
                    playsinline: 1,
                    rel: 0,
                },
                videoId,
            });
        })
        .catch((error: unknown) => {
            console.error('YoutubeIframePlayer.loadApi (promise):', error);
            mediaError = 'youtube api failed to load';
            emit('presence-change');
            syncMedia();
        });
});

onUnmounted(() => {
    pausePoll();
    disposeSeekPreview();
    try {
        player?.destroy();
    } catch (error) {
        console.error('YoutubeIframePlayer.destroy:', error);
        // Already gone.
    }
    player = null;
});

defineExpose({ applyActions, getLocalState, getMediaElement, getPresenceState });
</script>

<template>
    <div class="youtube-iframe-box">
        <div ref="mountRef" class="absolute inset-0 [&_iframe]:size-full"></div>
        <video-player class="absolute inset-0 block">
            <custom-video-skin class="block size-full">
                <youtube-media ref="mediaRef" class="hidden"></youtube-media>
            </custom-video-skin>
        </video-player>
        <p v-if="remoteSeekerProp" class="youtube-iframe-remote">
            {{ remoteSeekerProp }}
        </p>
    </div>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.youtube-iframe-box {
    @apply relative size-full min-h-0 overflow-hidden bg-black;
}

.youtube-iframe-remote {
    @apply pointer-events-none absolute bottom-20 left-2 w-fit rounded bg-black/70 px-2 py-1 text-xs text-white;
}
</style>
