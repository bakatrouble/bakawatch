// Room video player: Video.js v10 wrapper for HLS/progressive, // IFrame player for YouTube items.
// Playback corrections arrive imperatively // through applyActions.
<script setup lang="ts">
import { computed, ref, useTemplateRef } from 'vue';

import { type CaptionSelection, DEFAULT_CAPTION_SELECTION } from '../caption-selection';
import type { ChapterMark } from '../chapters';
import { usePlayerVolume } from '../composables/usePlayerVolume';
import type { CaptionChoice, StreamChoice } from '../media-choices';
import { installMediaDebugLog } from '../playerLog';
import type { SponsorMark } from '../sponsorblock';
import type { RemotePointerView } from '../stores/room-pointers';
import type { LocalPlayback, PresenceSnapshot, SyncAction } from '../sync';
import { extractYouTubeVideoId } from '../youtube';
import type { RoomPlayerApi, RoomPlayerEmits } from './room/room-player-types';
import { useRoomPlayerMediaEvents } from './room/useRoomPlayerMediaEvents';
import { useRoomPlayerSync } from './room/useRoomPlayerSync';
import RoomPointerLayer from './RoomPointerLayer.vue';
import VideoJsPlayer, { type VideoJsPlayerApi } from './video/VideoJsPlayer.vue';
import YoutubeIframePlayer from './YoutubeIframePlayer.vue';

export type { RoomPlayerApi } from './room/room-player-types';

const {
    advanceOnEnded: advanceOnEndedProp = null,
    caption: captionProp = DEFAULT_CAPTION_SELECTION,
    captions: captionsProp = [],
    chapters: chaptersProp = [],
    itemId: itemIdProp = null,
    mimeType: mimeTypeProp = null,
    playbackRate,
    remotePointers: remotePointersProp,
    remoteSeeker: remoteSeekerProp,
    roomId: roomIdProp,
    sourceUrl: sourceUrlProp,
    sponsorMarks: sponsorMarksProp = [],
    src,
    streamId: streamIdProp = null,
    streams: streamsProp = [],
    useHls,
    youtubeIframe: youtubeIframeProp,
} = defineProps<{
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
}>();

const emit = defineEmits<RoomPlayerEmits>();

const player = ref<VideoJsPlayerApi | null>(null);
const youtubePlayer = useTemplateRef<RoomPlayerApi>('youtubePlayer');
// IFrame path only for YouTube items (detected on the source URL).
const youtubeVideoId = computed(() =>
    youtubeIframeProp === true ? extractYouTubeVideoId(sourceUrlProp ?? src) : null,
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
    emit,
    itemId: () => itemIdProp ?? null,
    player: () => player.value,
    roomId: () => roomIdProp ?? null,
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
    onEnded,
    onAutoplayBlocked,
    resumeFromPrompt,
} = useRoomPlayerMediaEvents({
    advanceOnEnded: () => advanceOnEndedProp ?? null,
    autoplayBlocked,
    emit,
    itemId: () => itemIdProp ?? null,
    player: () => player.value,
    sync,
    volume,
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

defineExpose({ applyActions, getLocalState, getMediaElement, getPresenceState });
</script>

<template>
    <div class="room-player-box">
        <youtube-iframe-player
            v-if="youtubeVideoId !== null"
            ref="youtubePlayer"
            :video-id="youtubeVideoId"
            :playback-rate="playbackRate"
            :remote-seeker="remoteSeekerProp"
            :advance-on-ended="advanceOnEndedProp"
            :room-id="roomIdProp ?? null"
            @ready="$emit('ready')"
            @local-play="$emit('local-play')"
            @local-pause="$emit('local-pause')"
            @local-seek="$emit('local-seek', $event)"
            @local-seek-progress="$emit('local-seek-progress', $event)"
            @local-ended="$emit('local-ended', $event)"
            @presence-change="$emit('presence-change')"
            @seek-preview="(active, target) => $emit('seek-preview', active, target)"
            @item-error="(message) => $emit('item-error', itemIdProp ?? '', message)"
            @item-duration="(secs) => $emit('item-duration', itemIdProp ?? '', secs)"
            @item-title="(title) => $emit('item-title', itemIdProp ?? '', title)"
        />
        <video-js-player
            v-else
            ref="player"
            :src="src"
            :use-hls="useHls"
            :playback-rate="playbackRate"
            :streams="streamsProp"
            :captions="captionsProp"
            :stream-id="streamIdProp"
            :caption="captionProp"
            :mime-type="mimeTypeProp"
            :chapters="chaptersProp"
            :sponsor-marks="sponsorMarksProp"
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
            :remote-pointers="remotePointersProp ?? []"
            @cursor-point="(active, x, y) => $emit('cursor-point', active, x, y)"
        />
        <p v-if="remoteSeekerProp" class="room-player-remote">
            {{ remoteSeekerProp }}
        </p>
        <button
            v-if="autoplayBlocked && youtubeVideoId === null"
            type="button"
            class="absolute inset-0 m-auto size-fit rounded-md bg-black/70 px-6 py-3 text-base text-white"
            data-testid="click-to-play-prompt"
            @click="resumeFromPrompt"
        >
            Click to play
        </button>
    </div>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.room-player-box {
    @apply relative size-full min-h-0 overflow-hidden bg-black;
}

.room-player-remote {
    @apply absolute top-2 left-2 rounded bg-black/70 px-2 py-1 text-xs text-white;
}

/* An error dialog (the skin's) owns the box: the click-to-play prompt would
   sit on top of it, so the prompt yields while the dialog is up. */
.room-player-box:has([role='alertdialog']) [data-testid='click-to-play-prompt'] {
    display: none;
}
</style>
