// Room video player: Video.js v10 wrapper for HLS/progressive, // IFrame player for YouTube items.
// Playback corrections arrive imperatively // through applyActions.
<script setup lang="ts">
    import { computed, ref, useTemplateRef } from 'vue';
    import { usePlayerVolume } from '../../composables/usePlayerVolume';
    import {
        type CaptionSelection,
        DEFAULT_CAPTION_SELECTION,
    } from '../../player/caption-selection';
    import type { ChapterMark } from '../../player/chapters';
    import type { CaptionChoice, StreamChoice } from '../../player/media-choices';
    import { installMediaDebugLog } from '../../player/playerLog';
    import type { SponsorMark } from '../../player/sponsorblock';
    import type { LocalPlayback, PresenceSnapshot, SyncAction } from '../../player/sync';
    import { extractYouTubeVideoId } from '../../player/youtube';
    import type { RemotePointerView } from '../../stores/room-pointers';
    import RoomPointerLayer from './RoomPointerLayer.vue';
    import type { RoomPlayerApi, RoomPlayerEmits } from './room/room-player-types';
    import { useRoomPlayerMediaEvents } from './room/useRoomPlayerMediaEvents';
    import { useRoomPlayerSync } from './room/useRoomPlayerSync';
    import type { VideoJsPlayerApi } from './video/VideoJsPlayer.vue';
    import VideoJsPlayer from './video/VideoJsPlayer.vue';
    import YoutubeIframePlayer from './YoutubeIframePlayer.vue';

    export type { RoomPlayerApi };

    const props = withDefaults(
        defineProps<{
            src: string;
            useHls: boolean;
            playbackRate: number;
            remoteSeeker?: string | null;
            // Other viewers' shared pointers, already faded.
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
            // Chapters of the current item for the seekbar.
            chapters?: ChapterMark[];
            // SponsorBlock segments the room shows on the seekbar.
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

    const emit = defineEmits<RoomPlayerEmits>();

    const player = ref<VideoJsPlayerApi | null>(null);
    const youtubePlayer = useTemplateRef<RoomPlayerApi>('youtubePlayer');
    // IFrame path only for YouTube items (detected on the source URL).
    const youtubeVideoId = computed(() =>
        props.youtubeIframe === true ? extractYouTubeVideoId(props.sourceUrl ?? props.src) : null,
    );
    // The browser refused autoplay even muted: the element stays paused until
    // the viewer clicks the prompt (see resumeFromPrompt).
    const autoplayBlocked = ref(false);
    // The device's saved volume and mute: applied on every load, saved on
    // change. Targets the element the skin's own controls act on (the
    // <hlsjs-video> wrapper for HLS, not its unwrapped inner <video>), so
    // both stay in sync; see VideoJsPlayerApi.getVolumeTarget.
    const volume = usePlayerVolume(() => player.value?.getVolumeTarget() ?? null);

    // Echo/seek guards and the presence snapshots the room polls.
    const sync = useRoomPlayerSync({
        player: () => player.value,
        roomId: () => props.roomId ?? null,
        itemId: () => props.itemId ?? null,
        emit,
    });

    const {
        onReady,
        onPlay,
        onPause,
        onSeeked,
        onSeeking,
        onWaiting,
        onStalled,
        onPlaying,
        onCanplay,
        onLoadstart,
        onMediaError,
        onMediaResolving,
        onEnded,
        onAutoplayBlocked,
        resumeFromPrompt,
    } = useRoomPlayerMediaEvents({
        sync,
        emit,
        player: () => player.value,
        volume,
        autoplayBlocked,
        advanceOnEnded: () => props.advanceOnEnded ?? null,
        itemId: () => props.itemId ?? null,
    });

    // The active child: the IFrame player when chosen, else the Video.js one.
    const activePlayer = computed<RoomPlayerApi | null>(() => {
        if (youtubeVideoId.value !== null) {
            return youtubePlayer.value;
        }
        const handle = player.value;
        return handle ? sync.videoJsApi(handle) : null;
    });

    function applyActions(actions: SyncAction[]): void {
        activePlayer.value?.applyActions(actions);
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
        return activePlayer.value?.getMediaElement() ?? null;
    }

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
            @item-error="(message) => $emit('item-error', props.itemId ?? '', message)"
            @item-duration="(secs) => $emit('item-duration', props.itemId ?? '', secs)"
            @item-title="(title) => $emit('item-title', props.itemId ?? '', title)"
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
            @resolving="onMediaResolving"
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
            data-testid="click-to-play-prompt"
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
