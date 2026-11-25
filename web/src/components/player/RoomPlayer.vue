// Room video player: Video.js v10 wrapper for HLS/progressive, // IFrame player for YouTube items.
Playback corrections arrive imperatively // through applyActions.
<script setup lang="ts">
    import { computed, onUnmounted, ref, useTemplateRef, watch } from 'vue';
    import { usePlayerVolume } from '../../composables/usePlayerVolume';
    import {
        type CaptionSelection,
        DEFAULT_CAPTION_SELECTION,
    } from '../../player/caption-selection';
    import type { ChapterMark } from '../../player/chapters';
    import type { CaptionChoice, StreamChoice } from '../../player/media-choices';
    import { installMediaDebugLog, mediaSnapshot, playerLog } from '../../player/playerLog';
    import { scrubbing } from '../../player/scrubbing';
    import type { SponsorMark } from '../../player/sponsorblock';
    import type { LocalPlayback, PresenceSnapshot, SyncAction } from '../../player/sync';
    import { REMOTE_SEEK_LOCKOUT_MS } from '../../player/sync';
    import { extractYouTubeVideoId } from '../../player/youtube';
    import type { RemotePointerView } from '../../stores/room-pointers';
    import {
        logBufferEvent,
        logPlayerTransition,
        type PlayerTransition,
    } from '../../telemetry/events';
    import RoomPointerLayer from './RoomPointerLayer.vue';
    import { dismissPlayerError } from './skin/usePlayerSkin';
    import type { VideoJsPlayerApi } from './video/VideoJsPlayer.vue';
    import VideoJsPlayer from './video/VideoJsPlayer.vue';
    import YoutubeIframePlayer from './YoutubeIframePlayer.vue';

    export interface RoomPlayerApi {
        applyActions: (actions: SyncAction[]) => void;
        getLocalState: () => LocalPlayback | null;
        getPresenceState: () => PresenceSnapshot | null;
        getMediaElement: () => HTMLVideoElement | null;
    }

    const props = withDefaults(
        defineProps<{
            src: string;
            useHls: boolean;
            playbackRate: number;
            remoteSeeker?: string | null;
            // Other viewers' shared pointers (SYNC-270), already faded.
            remotePointers?: RemotePointerView[];
            youtubeIframe?: boolean;
            sourceUrl?: string;
            // Viewer media choices; each control-bar picker hides when
            // its list is empty.
            streams?: StreamChoice[];
            captions?: CaptionChoice[];
            streamId?: string | null;
            // Three-state subtitle choice; the player only renders it.
            caption?: CaptionSelection;
            // MIME type for extensionless local sources; null leaves the type to the HEAD probe.
            mimeType?: string | null;
            // Chapters of the current item for the seekbar (SYNC-260).
            chapters?: ChapterMark[];
            // SponsorBlock segments the room shows on the seekbar (SYNC-259).
            sponsorMarks?: SponsorMark[];
            // Queue advance: the current item's id when a next
            // item exists, else null. End-of-media emits `local-ended` instead
            // of the seek+pause stop; Embed/Player omit it (no queue advance there).
            advanceOnEnded?: string | null;
            // Room slug attached to player.transition telemetry.
            roomId?: string | null;
            // Current item id, attached to buffer telemetry.
            itemId?: string | null;
        }>(),
        {
            streams: () => [],
            captions: () => [],
            streamId: null,
            caption: () => DEFAULT_CAPTION_SELECTION,
            mimeType: null,
            chapters: () => [],
            sponsorMarks: () => [],
            advanceOnEnded: null,
            itemId: null,
        },
    );

    const emit = defineEmits<{
        (e: 'ready'): void;
        (e: 'local-play'): void;
        (e: 'local-pause'): void;
        (e: 'local-seek', positionSec: number): void;
        // A viewer's seek while scrubbing (throttled); the YouTube path
        // reports it, like the HTML path.
        (e: 'local-seek-progress', positionSec: number): void;
        // A viewer's seek still in progress (throttled); the server applies it without a log entry.
        (e: 'local-seek-progress', positionSec: number): void;
        (e: 'local-ended', itemId: string): void;
        (e: 'presence-change'): void;
        (e: 'seek-preview', active: boolean, targetMs: number | null): void;
        // This viewer's shared pointer (SYNC-270): normalized x/y in the picture rect.
        (e: 'cursor-point', active: boolean, x?: number, y?: number): void;
        (e: 'stream-change', id: string | null): void;
    }>();

    const player = ref<VideoJsPlayerApi | null>(null);
    const youtubePlayer = useTemplateRef<RoomPlayerApi>('youtubePlayer');
    // IFrame path only for YouTube items (detected on the source URL).
    const youtubeVideoId = computed(() =>
        props.youtubeIframe === true ? extractYouTubeVideoId(props.sourceUrl ?? props.src) : null,
    );
    // The active child: the IFrame player when chosen, else the Video.js one.
    const activePlayer = computed<RoomPlayerApi | null>(() => {
        if (youtubeVideoId.value !== null) {
            return youtubePlayer.value;
        }
        const handle = player.value;
        if (!handle) {
            return null;
        }
        return {
            applyActions: (actions: SyncAction[]) => applyToHandle(handle, actions),
            getLocalState: () => localStateOf(handle),
            getPresenceState: () => presenceStateOf(handle),
            getMediaElement: () => mediaElementOf(handle),
        };
    });
    // The play or pause this viewer just applied from the room. Its echo event (the
    // media element reporting the change) is not sent back; any other local play or
    // pause is sent, even right after a remote one.
    let echoKind: 'play' | 'pause' | null = null;
    let echoUntil = 0;
    // Every player transition carries the page's room slug.
    function logTransition(
        transition: PlayerTransition,
        timeSec: number,
        mediaErrorCode?: number,
    ): void {
        logPlayerTransition(transition, timeSec, mediaErrorCode, props.roomId ?? undefined);
    }
    // Buffering/error state for the presence heartbeat (polled, not rendered).
    let buffering = false;
    let mediaError: string | null = null;
    // The browser refused autoplay even muted: the element stays paused until
    // the viewer clicks the prompt (see resumeFromPrompt).
    const autoplayBlocked = ref(false);
    // The device's saved volume and mute: applied on every load, saved on
    // change. Targets the element the skin's own controls act on (the
    // <hlsjs-video> wrapper for HLS, not its unwrapped inner <video>), so
    // both stay in sync; see VideoJsPlayerApi.getVolumeTarget.
    const volume = usePlayerVolume(() => player.value?.getVolumeTarget() ?? null);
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

    const SEEK_PREVIEW_THROTTLE_MS = 200;
    // In-progress playback:seek reports (local-seek-progress): one per 250 ms
    // (~4/s). A 10 s scrub is ~40 in-progress plus 1 final seek on release,
    // inside the server's 60-cell playback:seek burst with its 10/s refill;
    // the final report is never throttled, so release always lands. Keep in
    // step with PLAYBACK_SEEK_CELLS/PERIOD in crates/ratelimit/src/room.rs.
    const SEEK_PROGRESS_THROTTLE_MS = 250;
    const SEEK_END_DEBOUNCE_MS = 250;

    // True (and consumed) when a local play/pause event is the echo of a remote one.
    function takeEcho(kind: 'play' | 'pause'): boolean {
        const echo = echoKind === kind && Date.now() < echoUntil;
        echoKind = null;
        return echo;
    }

    function mediaElement(): HTMLVideoElement | null {
        return player.value?.getMediaElement() ?? null;
    }

    // Whether the media element of this player has a source attached. A fresh
    // element on its way to the item's stream has none yet (its `currentSrc`
    // is empty); its events say nothing about the viewer until it does. A
    // provider without a media element (the YouTube iframe) has nothing to
    // attach and always counts as attached.
    function sourceAttached(): boolean {
        const media = mediaElement();
        return media === null || media.currentSrc !== '';
    }

    function readTimeSec(): number {
        return player.value?.currentTimeSec() ?? 0;
    }

    function onReady(): void {
        volume.apply();
        emit('ready');
    }

    function onPlay(): void {
        const echo = takeEcho('play');
        autoplayBlocked.value = false;
        playerLog('local', 'play', { echo, ...mediaSnapshot(mediaElement()) });
        if (!echo) {
            emit('local-play');
        }
        logTransition('play', readTimeSec());
        emit('presence-change');
    }

    function onPause(): void {
        const echo = takeEcho('pause');
        playerLog('local', 'pause', { echo, ...mediaSnapshot(mediaElement()) });
        // After `ended` the pause is already reported by onEnded (with the end
        // position); a second bare pause would only double-send. A pause from
        // an element with no source attached yet is not a viewer action either:
        // the queue advanced onto a lazy item and its player mounts before the
        // stream attaches, so reporting it would pause the room before the new
        // item can start.
        if (!echo && mediaElement()?.ended !== true && sourceAttached()) {
            emit('local-pause');
        }
        logTransition('pause', readTimeSec());
        emit('presence-change');
    }

    function onSeeked(): void {
        // Only the final position of a viewer's own seek is reported. A seek
        // applied from the room is marked when it is applied and is not reported.
        if (remoteSeekPending) {
            remoteSeekPending = false;
        } else if (scrubbing.value) {
            scrubSeekPending = true;
        } else {
            seekGuardUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
            emit('local-seek', readTimeSec());
        }
        emit('presence-change');
        scheduleSeekEnd();
    }

    // The scrub ended: report the final position once, if the scrub moved it.
    watch(scrubbing, (active) => {
        if (active || !scrubSeekPending) {
            return;
        }
        scrubSeekPending = false;
        // Not gated by the remote lockout: remote seeks are marked when applied, so
        // this is always the viewer's own seek and must reach the room.
        seekGuardUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
        emit('local-seek', readTimeSec());
    });

    function onSeeking(): void {
        const now = Date.now();
        // Report the viewer's seek while it is in progress (throttled), so the room
        // follows the scrub. Seeks applied from the room are skipped.
        if (!remoteSeekPending && now - lastLocalSeekAt >= SEEK_PROGRESS_THROTTLE_MS) {
            lastLocalSeekAt = now;
            emit('local-seek-progress', readTimeSec());
        }
        if (now - lastPreviewSentAt < SEEK_PREVIEW_THROTTLE_MS) {
            return;
        }
        lastPreviewSentAt = now;
        emit('seek-preview', true, Math.max(0, Math.round(readTimeSec() * 1000)));
    }

    function scheduleSeekEnd(): void {
        if (seekEndTimer !== null) {
            window.clearTimeout(seekEndTimer);
        }
        seekEndTimer = window.setTimeout(() => {
            seekEndTimer = null;
            lastPreviewSentAt = 0;
            emit('seek-preview', false, null);
        }, SEEK_END_DEBOUNCE_MS);
    }

    // A stall in playback (waiting or stalled): one buffer event per stall.
    function noteStall(): void {
        if (!buffering) {
            logTransition('loading-start', readTimeSec());
            logBufferEvent(props.itemId, props.roomId ?? undefined);
        }
        buffering = true;
        emit('presence-change');
    }

    function onWaiting(): void {
        noteStall();
    }

    function onStalled(): void {
        noteStall();
    }

    function onPlaying(): void {
        if (buffering) {
            logTransition('loading-end', readTimeSec());
        }
        buffering = false;
        clearRecoveredError();
        emit('presence-change');
    }

    function onCanplay(): void {
        if (buffering) {
            logTransition('loading-end', readTimeSec());
        }
        buffering = false;
        clearRecoveredError();
        emit('presence-change');
        // The room's drift correction skips a stalled element, so a freshly
        // loaded source (a switched audio rendition) gets its position and play
        // state once it can play, not while it is still loading.
        emit('ready');
    }

    function onLoadstart(): void {
        logTransition('loading-start', readTimeSec());
        buffering = true;
        mediaError = null;
        volume.apply();
    }

    // Playback is running again on an element without an error: drop the
    // presence error and the engine's error dialog left by an earlier failed
    // load (a transient start error that recovered must not stay on screen).
    function clearRecoveredError(): void {
        const media = mediaElement();
        if (!media || media.error !== null) {
            return;
        }
        mediaError = null;
        dismissPlayerError(media);
    }

    function onMediaError(): void {
        buffering = false;
        mediaError = describeError();
        logTransition('error', readTimeSec(), mediaElement()?.error?.code ?? 0);
        emit('presence-change');
    }

    function onEnded(): void {
        // The clip reached its end. With a next item queued the room advances
        // (`local-ended` for `playlist:advance` reason `ended`); otherwise the
        // end position plus the pause stop the room instead of replaying the
        // tail. Neither path is suppression-gated.
        const media = mediaElement();
        const duration = media?.duration;
        const endSec =
            typeof duration === 'number' && Number.isFinite(duration) && duration > 0
                ? duration
                : readTimeSec();
        playerLog('local', 'ended', { t: endSec, ...mediaSnapshot(media) });
        logTransition('pause', endSec);
        if (props.advanceOnEnded) {
            emit('local-ended', props.advanceOnEnded);
        } else {
            emit('local-seek', Math.max(0, endSec));
            emit('local-pause');
        }
        emit('presence-change');
    }

    // The browser refused autoplay even muted: show the click-to-play prompt
    // and nudge presence so the room shows the paused state.
    function onAutoplayBlocked(): void {
        playerLog('local', 'autoplay-blocked', mediaSnapshot(mediaElement()));
        autoplayBlocked.value = true;
        emit('presence-change');
    }

    // Runs from the prompt's click, so the browser grants a user gesture:
    // unmute (the wrapper muted it) and play. The echo guard keeps the
    // resulting play event from being sent to the room as a viewer action.
    function resumeFromPrompt(): void {
        const handle = player.value;
        const media = mediaElement();
        if (!handle || !media) {
            return;
        }
        // The saved volume and mute, not a forced unmute: a mute the viewer chose stays.
        volume.apply();
        echoKind = 'play';
        echoUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
        try {
            handle.play();
        } catch {
            // Media mid-rebuild; the prompt stays until the next play succeeds.
        }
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
                    echoKind = action.kind;
                    echoUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS;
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

    function applyActions(actions: SyncAction[]): void {
        const active = activePlayer.value;
        if (!active) {
            return;
        }
        if (youtubeVideoId.value !== null) {
            active.applyActions(actions);
            return;
        }
        const handle = player.value;
        if (handle) {
            applyToHandle(handle, actions);
        }
    }

    function getLocalState(): LocalPlayback | null {
        return activePlayer.value?.getLocalState() ?? null;
    }

    function getPresenceState(): PresenceSnapshot | null {
        return activePlayer.value?.getPresenceState() ?? null;
    }

    function getMediaElement(): HTMLVideoElement | null {
        if (youtubeVideoId.value !== null) {
            return null;
        }
        const handle = player.value;
        return handle ? mediaElementOf(handle) : null;
    }

    onUnmounted(() => {
        if (seekEndTimer !== null) {
            window.clearTimeout(seekEndTimer);
            seekEndTimer = null;
        }
    });

    installMediaDebugLog();

    defineExpose({ applyActions, getLocalState, getPresenceState, getMediaElement });
</script>

<template>
    <div class="room-player-box">
        <youtube-iframe-player
            v-if="youtubeVideoId !== null"
            ref="youtubePlayer"
            :video-id="youtubeVideoId"
            :playback-rate="props.playbackRate"
            :remote-seeker="props.remoteSeeker"
            :advance-on-ended="props.advanceOnEnded"
            :room-id="props.roomId ?? null"
            @ready="$emit('ready')"
            @local-play="$emit('local-play')"
            @local-pause="$emit('local-pause')"
            @local-seek="$emit('local-seek', $event)"
            @local-seek-progress="$emit('local-seek-progress', $event)"
            @local-ended="$emit('local-ended', $event)"
            @presence-change="$emit('presence-change')"
            @seek-preview="(active, target) => $emit('seek-preview', active, target)"
        />
        <video-js-player
            v-else
            ref="player"
            :src="props.src"
            :use-hls="props.useHls"
            :playback-rate="props.playbackRate"
            :streams="props.streams"
            :captions="props.captions"
            :stream-id="props.streamId"
            :caption="props.caption"
            :mime-type="props.mimeType"
            :chapters="props.chapters"
            :sponsor-marks="props.sponsorMarks"
            class="size-full"
            @ready="onReady"
            @play="onPlay"
            @pause="onPause"
            @seeked="onSeeked"
            @seeking="onSeeking"
            @waiting="onWaiting"
            @stalled="onStalled"
            @playing="onPlaying"
            @canplay="onCanplay"
            @loadstart="onLoadstart"
            @error="onMediaError"
            @ended="onEnded"
            @autoplay-blocked="onAutoplayBlocked"
            @stream-change="$emit('stream-change', $event)"
        />
        <room-pointer-layer
            :native="youtubeVideoId === null"
            :remote-pointers="props.remotePointers ?? []"
            @cursor-point="(active, x, y) => $emit('cursor-point', active, x, y)"
        />
        <p v-if="props.remoteSeeker" class="room-player-remote">
            {{ props.remoteSeeker }}
        </p>
        <button
            v-if="autoplayBlocked && youtubeVideoId === null"
            type="button"
            class="absolute inset-0 m-auto size-fit rounded bg-black/70 px-4 py-2 text-sm text-white"
            @click="resumeFromPrompt"
        >
            Click to play
        </button>
    </div>
</template>

<style scoped>
    @reference "../../style.css";

    .room-player-box {
        @apply relative size-full min-h-0 overflow-hidden bg-black;
    }

    .room-player-remote {
        @apply absolute top-2 left-2 rounded bg-black/70 px-2 py-1 text-xs text-white;
    }
</style>
