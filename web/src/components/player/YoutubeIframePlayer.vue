// YouTube IFrame player (SYNC-115): official IFrame Player API instead of the proxy/HLS path. //
Chromeless (controls=0; our bar covers the standard features); the top strip stays clear for //
YouTube branding, title and links. State changes map to the same local-* emits as the HLS player //
so sync logic does not fork; no mouseover/touch handlers (the control bar is the only layer).
<script setup lang="ts">
    import { useEventListener, useIntervalFn } from '@vueuse/core';
    import { onMounted, onUnmounted, ref, watch } from 'vue';
    import { useSeekPreview } from '../../composables/useSeekPreview';
    import { useYoutubeMenus } from '../../composables/useYoutubeMenus';
    import type { LocalPlayback, PresenceSnapshot, SyncAction } from '../../player/sync';
    import { REMOTE_SEEK_LOCKOUT_MS } from '../../player/sync';
    import { YOUTUBE_PLAYER_STATE, youtubeStateToSyncEvent } from '../../player/youtube';
    import {
        loadYouTubeApi,
        readAvailableRates,
        readClock,
        readDuration,
        readPlayerState,
        readVolume,
        type YTPlayer,
    } from '../../player/youtube-api';
    import { logPlayerTransition, type PlayerTransition } from '../../telemetry/events';
    import YoutubeControls from './YoutubeControls.vue';

    const props = defineProps<{
        videoId: string;
        playbackRate: number;
        remoteSeeker?: string | null;
        // Queue advance (SYNC-144/146): the current item's id when a next item
        // exists, else null. Ended media emits `local-ended` with this id
        // instead of the seek+pause stop.
        advanceOnEnded?: string | null;
        // Room slug attached to player.transition telemetry (SYNC-149).
        roomId?: string | null;
    }>();

    const emit = defineEmits<{
        (e: 'ready'): void;
        (e: 'local-play'): void;
        (e: 'local-pause'): void;
        (e: 'local-seek', positionSec: number): void;
        (e: 'local-ended', itemId: string): void;
        (e: 'presence-change'): void;
        (e: 'seek-preview', active: boolean, targetMs: number | null): void;
    }>();

    const boxRef = ref<HTMLDivElement | null>(null);
    const mountRef = ref<HTMLDivElement | null>(null);
    let player: YTPlayer | null = null;
    let suppressUntil = 0;
    let buffering = false;
    let mediaError: string | null = null;

    // Every player transition carries the parent player's room slug (SYNC-149).
    function logTransition(
        transition: PlayerTransition,
        timeSec: number,
        mediaErrorCode?: number,
    ): void {
        logPlayerTransition(transition, timeSec, mediaErrorCode, props.roomId ?? undefined);
    }

    const POLL_MS = 500;
    // Polled only while mounted: same start point (onMounted) and first tick
    // (500 ms later) as the previous setInterval.
    const { pause: pausePoll, resume: resumePoll } = useIntervalFn(pollPlayer, POLL_MS, {
        immediate: false,
    });
    useEventListener(document, 'fullscreenchange', onFullscreenChange);
    const {
        onScrub,
        scheduleSeekEnd,
        dispose: disposeSeekPreview,
    } = useSeekPreview((active, target) => emit('seek-preview', active, target));

    // Control-bar state, polled from the player on a timer.
    const playing = ref(false);
    const currentSec = ref(0);
    const durationSec = ref(0);
    const volume = ref(100);
    const muted = ref(false);
    const rate = ref(1);
    const availableRates = ref<number[]>([0.25, 0.5, 1, 1.5, 2]);
    const {
        captionTracks,
        captionSelected,
        qualityLevels,
        qualitySelected,
        refreshMenus,
        chooseCaption,
        chooseQuality,
    } = useYoutubeMenus(() => player);
    const isFullscreen = ref(false);

    function applyRoomRate(): void {
        if (player && Number.isFinite(props.playbackRate) && props.playbackRate > 0) {
            try {
                player.setPlaybackRate(props.playbackRate);
                rate.value = props.playbackRate;
            } catch {
                // Default rate stands; sync actions converge it.
            }
        }
    }

    function pollPlayer(): void {
        if (!player) {
            return;
        }
        refreshMenus();
        const clock = readClock(player);
        if (clock) {
            currentSec.value = clock.timeSec;
        }
        try {
            const duration = player.getDuration();
            if (Number.isFinite(duration) && duration > 0) {
                durationSec.value = duration;
            }
        } catch {
            // Not ready yet; next tick retries.
        }
        const snapshot = readVolume(player);
        if (snapshot) {
            volume.value = snapshot.volume;
            muted.value = snapshot.muted;
        }
        const rates = readAvailableRates(player);
        if (rates) {
            availableRates.value = rates;
        }
    }

    function onStateChange(data: unknown): void {
        const state = typeof data === 'number' ? data : YOUTUBE_PLAYER_STATE.unstarted;
        const ended = state === YOUTUBE_PLAYER_STATE.ended;
        playing.value = state === YOUTUBE_PLAYER_STATE.playing;
        buffering = state === YOUTUBE_PLAYER_STATE.buffering;
        const syncEvent = youtubeStateToSyncEvent(state);
        if (syncEvent !== null) {
            // Ended media bypasses the lockout. With a next item queued the room
            // advances instead of stopping: `local-ended` replaces the end seek
            // plus pause; otherwise the end goes first so the room stops.
            if (ended && props.advanceOnEnded) {
                emit('local-ended', props.advanceOnEnded);
            } else if (ended || Date.now() >= suppressUntil) {
                if (ended) emit('local-seek', Math.max(0, currentSec.value));
                if (syncEvent === 'local-play') emit('local-play');
                else emit('local-pause');
            }
            logTransition(syncEvent === 'local-play' ? 'play' : 'pause', currentSec.value);
        }
        emit('presence-change');
    }

    function onSeekCommit(targetSec: number): void {
        if (!player) {
            return;
        }
        try {
            player.seekTo(Math.max(0, targetSec), true);
        } catch {
            return;
        }
        if (Date.now() >= suppressUntil) {
            emit('local-seek', Math.max(0, targetSec));
        }
        emit('presence-change');
        scheduleSeekEnd();
    }

    function setPlaying(want: boolean): void {
        try {
            if (want) {
                player?.playVideo();
            } else {
                player?.pauseVideo();
            }
        } catch {
            // Provider mid-rebuild; the next room:control tick retries.
        }
    }

    function onVolume(level: number): void {
        if (!player) {
            return;
        }
        try {
            player.setVolume(level);
            if (level > 0 && player.isMuted()) {
                player.unMute();
            }
            pollPlayer();
        } catch {
            // Next poll converges.
        }
    }

    function onToggleMute(): void {
        if (!player) {
            return;
        }
        try {
            if (player.isMuted()) {
                player.unMute();
            } else {
                player.mute();
            }
            pollPlayer();
        } catch {
            // Next poll converges.
        }
    }

    function onToggleFullscreen(): void {
        const box = boxRef.value;
        if (!box) {
            return;
        }
        try {
            if (document.fullscreenElement) {
                void document.exitFullscreen();
            } else {
                void box.requestFullscreen();
            }
        } catch {
            // Fullscreen unavailable; the inline player keeps working.
        }
    }

    function onFullscreenChange(): void {
        isFullscreen.value = document.fullscreenElement === boxRef.value;
    }

    function applyActions(actions: SyncAction[]): void {
        if (!player) {
            return;
        }
        suppressUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
        for (const action of actions) {
            try {
                if (action.kind === 'play') {
                    player.playVideo();
                } else if (action.kind === 'pause') {
                    player.pauseVideo();
                } else if (action.kind === 'seek') {
                    player.seekTo(Math.max(0, action.targetSec), true);
                } else if (action.kind === 'set-rate') {
                    player.setPlaybackRate(action.rate);
                }
            } catch {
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
            paused: state !== YOUTUBE_PLAYER_STATE.playing,
            currentTimeSec: clock.timeSec,
            playbackRate: clock.rate,
            ended: state === YOUTUBE_PLAYER_STATE.ended,
            durationSec: readDuration(player),
        };
    }

    function getPresenceState(): PresenceSnapshot | null {
        const clock = readClock(player);
        if (!clock) {
            return null;
        }
        return {
            paused: readPlayerState(player) !== YOUTUBE_PLAYER_STATE.playing,
            loading: buffering,
            error: mediaError,
            currentTimeMs: Math.max(0, Math.round(clock.timeSec * 1000)),
        };
    }

    function getMediaElement(): HTMLVideoElement | null {
        return null;
    }

    watch(
        () => props.videoId,
        (next, prev) => {
            if (next !== prev && player && next !== '') {
                suppressUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
                try {
                    player.cueVideoById(next);
                    mediaError = null;
                    applyRoomRate();
                } catch {
                    // The next snapshot rebuilds the player.
                }
            }
        },
    );

    onMounted(() => {
        resumePoll();
        if (!mountRef.value) {
            return;
        }
        void loadYouTubeApi()
            .then((api) => {
                if (!mountRef.value) {
                    return;
                }
                player = new api.Player(mountRef.value, {
                    videoId: props.videoId,
                    // Chromeless: our bar covers the standard features. modestbranding
                    // is deprecated (no effect, left unset); origin is the documented
                    // anti-hijack measure; rel=0 keeps endscreens on-channel.
                    playerVars: {
                        controls: 0,
                        playsinline: 1,
                        rel: 0,
                        origin: window.location.origin,
                    },
                    events: {
                        onReady: () => {
                            applyRoomRate();
                            pollPlayer();
                            refreshMenus();
                            emit('ready');
                        },
                        onStateChange: (event) => onStateChange(event.data),
                        onPlaybackRateChange: (event) => {
                            if (typeof event.data === 'number' && event.data > 0)
                                rate.value = event.data;
                        },
                        onApiChange: () => refreshMenus(),
                        onError: (event) => {
                            buffering = false;
                            mediaError =
                                typeof event.data === 'number'
                                    ? `youtube error ${event.data}`
                                    : 'youtube error';
                            logTransition('error', currentSec.value, 0);
                            emit('presence-change');
                        },
                    },
                });
            })
            .catch(() => {
                mediaError = 'youtube api failed to load';
                emit('presence-change');
            });
    });

    onUnmounted(() => {
        pausePoll();
        disposeSeekPreview();
        try {
            player?.destroy();
        } catch {
            // Already gone.
        }
        player = null;
    });

    defineExpose({ applyActions, getLocalState, getPresenceState, getMediaElement });
</script>

<template>
    <div ref="boxRef" class="youtube-iframe-box">
        <div ref="mountRef" class="absolute inset-0 [&_iframe]:size-full" />
        <div class="youtube-iframe-stack">
            <p v-if="props.remoteSeeker" class="youtube-iframe-remote">
                {{ props.remoteSeeker }}
            </p>
            <youtube-controls
                :playing="playing"
                :current-sec="currentSec"
                :duration-sec="durationSec"
                :volume="volume"
                :muted="muted"
                :playback-rate="rate"
                :available-rates="availableRates"
                :caption-tracks="captionTracks"
                :caption-selected="captionSelected"
                :quality-levels="qualityLevels"
                :quality-selected="qualitySelected"
                :is-fullscreen="isFullscreen"
                @play="setPlaying(true)"
                @pause="setPlaying(false)"
                @scrub="onScrub"
                @seek="onSeekCommit"
                @volume="onVolume"
                @toggle-mute="onToggleMute"
                @rate="player?.setPlaybackRate($event)"
                @caption="chooseCaption"
                @quality="chooseQuality"
                @toggle-fullscreen="onToggleFullscreen"
            />
        </div>
    </div>
</template>

<style scoped>
    @reference "../../style.css";

    .youtube-iframe-box {
        @apply relative size-full min-h-0 overflow-hidden bg-black;
    }

    .youtube-iframe-stack {
        @apply pointer-events-none absolute inset-0 flex flex-col justify-end;
    }

    .youtube-iframe-remote {
        @apply pointer-events-none mx-2 mb-1 w-fit rounded bg-black/70 px-2 py-1 text-xs text-white;
    }
</style>
