/* Video.js v10 wrapper: the default video preset, video-player around our own Vue skin
(skin/VideoSkin.vue, pixel-identical to the packaged video-skin), with hlsjs-video for HLS and a
native video element for progressive sources. The skin already owns the settings menu (quality,
captions, playback rate), so there are no custom control-bar pickers. Emits the playback signals
RoomPlayer maps upward; stream and caption choices from props or the skin menu converge through the
player store. */
<script setup lang="ts">
import '@videojs/html/media/hlsjs-video';
import '@videojs/html/video/player';
import { type VideoPlayerStore, selectQuality, selectTextTrack } from '@videojs/html';
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';

import { provideCaptionMenu } from '../../caption-format';
import {
    type CaptionSelection,
    DEFAULT_CAPTION_SELECTION,
    assCaptionForLabel,
    assCaptionForSelection,
    captionLabelForSelection,
    engineLabels,
    isAssFormat,
} from '../../caption-selection';
import type { ChapterMark } from '../../chapters';
import type { CaptionChoice, StreamChoice } from '../../media-choices';
import { provideQualityMenu } from '../../quality-menu';
import { captionsHidden, secondaryCaptionFor } from '../../second-caption';
import type { SponsorMark } from '../../sponsorblock';
import { heightForStreamId, separateStreamSources, srcForStreamId } from '../../videojs-choices';
import CustomVideoSkin from '../skin/VideoSkin.vue';
import AssSubtitles from './AssSubtitles.vue';
import { type PlayableMedia, useVideoJsControls } from './useVideoJsControls';
import { useVideoSource } from './useVideoSource';

export interface VideoJsPlayerApi {
    play: () => void;
    pause: () => void;
    seek: (targetSec: number) => void;
    setPlaybackRate: (rate: number) => void;
    paused: () => boolean;
    currentTimeSec: () => number;
    playbackRateValue: () => number;
    getMediaElement: () => HTMLVideoElement | null;
    // The element the player's own skin controls (quality, volume, mute)
    // act on: a native <video>, or for HLS the <hlsjs-video> wrapper
    // itself, not its unwrapped inner <video> (getMediaElement). The
    // wrapper proxies volume/muted through its own attribute-backed
    // setters, so writing to the unwrapped element instead desyncs them:
    // a later skin toggle computes a no-op against the wrapper's own
    // (stale) idea of its attribute and never reaches the real media.
    getVolumeTarget: () => PlayableMedia | null;
}

const props = withDefaults(
    defineProps<{
        src: string;
        useHls: boolean;
        playbackRate: number;
        streams?: StreamChoice[];
        captions?: CaptionChoice[];
        streamId?: string | null;
        // Three-state subtitle choice: no choice yet (item default), off,
        // or one track. The player only renders it.
        caption?: CaptionSelection;
        // MIME type for extensionless sources (local-file range route);
        // null leaves source selection exactly as before.
        mimeType?: string | null;
        // Chapters of the item for the seekbar; empty for none.
        chapters?: ChapterMark[];
        // SponsorBlock segments the room shows on the seekbar.
        sponsorMarks?: SponsorMark[];
    }>(),
    {
        caption: () => DEFAULT_CAPTION_SELECTION,
        captions: () => [],
        chapters: () => [],
        mimeType: null,
        sponsorMarks: () => [],
        streamId: null,
        streams: () => [],
    },
);

// Every payload-free playback signal RoomPlayer maps upward.
type PlayerEvent =
    | 'ready'
    | 'play'
    | 'pause'
    | 'seeking'
    | 'seeked'
    | 'waiting'
    | 'stalled'
    | 'playing'
    | 'canplay'
    | 'loadstart'
    | 'timeupdate'
    | 'ended'
    | 'error'
    | 'autoplay-blocked';

const emit = defineEmits<{
    (e: PlayerEvent): void;
    (e: 'stream-change', id: string | null): void;
}>();

// The v10 player element owns the store; the media element (a native
// video element or hlsjs-video, which forwards the same media API) plays.
type PlayerElement = HTMLElement & { readonly store: VideoPlayerStore };
type QualityState = NonNullable<ReturnType<typeof selectQuality>>;
type VideoRendition = QualityState['videoRenditionList'][number];
type CaptionState = NonNullable<ReturnType<typeof selectTextTrack>>;
type CaptionTrackList = CaptionState['textTrackList'];
type CaptionTrack = CaptionTrackList[number];

const playerRef = ref<PlayerElement | null>(null);
const mediaRef = ref<PlayableMedia | null>(null);
let ready = false;
let unsubscribe: (() => void) | null = null;
// Last quality we enforced ourselves, so store updates can tell our pins
// apart from the user's skin-menu picks (which we adopt + emit).
let appliedHeight: number | null = null;

// Caption tracks must be same-origin: the server still puts raw upstream
// URLs (e.g. youtube.com/api/timedtext, no CORS headers) on the wire, and
// handing one to a track element fails the fetch with a console CORS
// error. Skipped tracks stay out of the player until they are proxied.
function isSameOriginUrl(src: string): boolean {
    try {
        return new URL(src, window.location.href).origin === window.location.origin;
    } catch (error) {
        console.error('[video-player] caption track URL did not parse; skipped', error);
        return false;
    }
}

// The track menu lists the styled tracks and tags each caption with its format.
provideCaptionMenu(() => ({ selection: props.caption, tracks: props.captions }));

// A per-quality ladder (each stream its own master): the chosen stream's src
// is the loaded source and the menu lists the streams. Otherwise the item
// source loads and the chosen height pins a rendition inside its master.
const separateStreams = computed(() => separateStreamSources(props.streams));
const effectiveSrc = computed(() => srcForStreamId(props.streams, props.streamId, props.src));
provideQualityMenu(() => ({
    pick: (id) => emit('stream-change', id),
    separate: separateStreams.value,
    streamId: props.streamId,
    streams: props.streams,
}));

// Styled (ASS/SSA) tracks are drawn by the overlay, never as native cues.
const playableCaptions = computed(() =>
    props.captions.filter(
        (track) => track.src !== '' && !isAssFormat(track.format) && isSameOriginUrl(track.src),
    ),
);

// The engine label of each caption track (unique across the item, so the
// <track> label and every label lookup below name one track each).
const trackLabels = computed(() => engineLabels(props.captions));

function wantedCaptionLabel(): string | null {
    return captionLabelForSelection(props.caption, props.captions);
}

// The styled tracks the two overlays draw: the primary choice, and the second track
// (secondary-caption) unless it repeats the primary one.
const primaryAssTrack = computed(() => assCaptionForSelection(props.caption, props.captions));
const secondaryAssTrack = computed(() =>
    captionsHidden.value
        ? null
        : assCaptionForLabel(
              secondaryCaptionFor(captionLabelForSelection(props.caption, props.captions)),
              props.captions,
          ),
);

function streamIdForHeight(height: number | null | undefined): string | null {
    if (height === null || height === undefined) {
        return null;
    }
    return props.streams.find((stream) => stream.height === height)?.id ?? null;
}

function isCaptionTrack(track: { kind: string }): boolean {
    return track.kind === 'captions' || track.kind === 'subtitles';
}

// Engine mid-rebuild: the next store update retries, so the failure is logged
// and the caller returns without a change.
function readQualityState(player: PlayerElement): QualityState | undefined {
    try {
        return selectQuality(player.store.state);
    } catch (error) {
        console.error('[video-player] reading quality state failed', error);
        return undefined;
    }
}

function readCaptionState(player: PlayerElement): CaptionState | undefined {
    try {
        return selectTextTrack(player.store.state);
    } catch (error) {
        console.error('[video-player] reading caption state failed', error);
        return undefined;
    }
}

// A skin-menu pick made while our props say otherwise is adopted and
// emitted so the room persists the preference.
function adoptSelectedRendition(selected: VideoRendition | null): boolean {
    if (!selected || selected.height === appliedHeight) {
        return false;
    }
    appliedHeight = selected.height ?? null;
    emit('stream-change', streamIdForHeight(selected.height));
    return true;
}

// Pin the engine rendition matching the chosen stream (auto releases the
// pin so ABR decides again).
function pinWantedRendition(quality: QualityState): void {
    const wanted = heightForStreamId(props.streams, props.streamId);
    if (wanted === appliedHeight) {
        return;
    }
    const match =
        wanted !== null
            ? (quality.videoRenditionList.find((rendition) => rendition.height === wanted) ?? null)
            : null;
    quality.selectVideoRendition(match ? match.id : 'auto');
    appliedHeight = wanted;
}

function syncQuality(): void {
    // A ladder loads the chosen stream directly; its single rendition must
    // not be adopted back over the pick.
    if (separateStreams.value) {
        return;
    }
    const player = playerRef.value;
    if (!player || !isHlsMedia.value) {
        return;
    }
    const quality = readQualityState(player);
    if (!quality || quality.videoRenditionList.length === 0) {
        return;
    }
    const selected = quality.videoRenditionList.find((rendition) => rendition.selected) ?? null;
    try {
        if (!adoptSelectedRendition(selected)) {
            pinWantedRendition(quality);
        }
    } catch (error) {
        console.error('[video-player] syncing quality failed', error);
    }
}

function findShowingCaption(tracks: CaptionTrackList, managed: Set<string>): CaptionTrack | null {
    return (
        tracks.find(
            (track) =>
                isCaptionTrack(track) && track.mode === 'showing' && managed.has(track.label),
        ) ?? null
    );
}

function findCaptionByLabel(tracks: CaptionTrackList, label: string): CaptionTrack | null {
    return tracks.find((track) => isCaptionTrack(track) && track.label === label) ?? null;
}

function applyCaptionSelection(
    state: CaptionState,
    showing: CaptionTrack | null,
    entry: CaptionTrack | null,
): void {
    try {
        if (showing !== null) {
            // Replace the wrong managed track, or clear it when off.
            state.selectSubtitlesTrack(entry ? entry.id : null);
        } else if (entry) {
            state.selectSubtitlesTrack(entry.id);
        }
        // Otherwise the wanted track has no entry yet; the next store
        // update retries.
    } catch (error) {
        console.error('[video-player] applying caption selection failed', error);
    }
}

// Server caption tracks render as track children; selection flips the
// showing track through the store. The player only converges the engine
// to the app's three-state choice (off clears the managed track, a track
// replaces it); in-manifest tracks the server did not list are left
// alone, and a wanted track with no engine entry yet (cross-origin
// skipped, or cues still loading) waits for the next store update. Picks
// from the skin are reported to the views separately (caption picks), so
// nothing here needs to guess user intent.
function convergeCaptions(player: PlayerElement): void {
    const state = readCaptionState(player);
    if (!state) {
        return;
    }
    const managed = new Set(trackLabels.value.values());
    const showing = findShowingCaption(state.textTrackList, managed);
    const wanted = wantedCaptionLabel();
    if (wanted === (showing?.label ?? null)) {
        return;
    }
    const entry = wanted === null ? null : findCaptionByLabel(state.textTrackList, wanted);
    applyCaptionSelection(state, showing, entry);
}

function syncCaptions(): void {
    const player = playerRef.value;
    if (!player || props.captions.length === 0) {
        return;
    }
    convergeCaptions(player);
}

function onStoreChange(): void {
    syncQuality();
    syncCaptions();
}

// Source loading (engine flip, CORS mode and its fallback) lives in
// useVideoSource; the skin's store updates stay here.
const { isHlsMedia, crossOrigin, applySource, onMediaError, cancel } = useVideoSource({
    media: () => mediaRef.value,
    mimeType: () => props.mimeType,
    onError: () => emit('error'),
    src: () => effectiveSrc.value,
    useHls: () => props.useHls,
});

function onLoadedMetadata(): void {
    // A remounted media element (engine flip) resets to the default rate.
    setPlaybackRate(props.playbackRate);
    if (!ready) {
        ready = true;
        emit('ready');
    }
    onStoreChange();
}

// Play/pause/seek/rate primitives (same exposed handle); the component
// keeps mount/dispose ownership here.
const {
    play,
    pause,
    seek,
    setPlaybackRate,
    paused,
    currentTimeSec,
    playbackRateValue,
    getMediaElement,
} = useVideoJsControls(
    () => mediaRef.value,
    () => emit('autoplay-blocked'),
);

function getVolumeTarget(): PlayableMedia | null {
    return mediaRef.value;
}

onMounted(() => {
    const player = playerRef.value;
    if (player) {
        try {
            unsubscribe = player.store.subscribe(onStoreChange);
        } catch (error) {
            console.error('[video-player] subscribing to the store failed', error);
            unsubscribe = null;
        }
    }
    applySource();
});

watch(mediaRef, (media) => {
    if (media) {
        applySource();
    }
});

watch(effectiveSrc, () => applySource());

watch(
    () => props.useHls,
    () => applySource(),
);

watch(
    () => props.playbackRate,
    (next) => setPlaybackRate(next),
);

watch([() => props.streams, () => props.streamId], () => syncQuality());

watch([() => props.captions, () => props.caption], () => {
    syncCaptions();
});

onBeforeUnmount(() => {
    ready = false;
    cancel();
    if (unsubscribe) {
        try {
            unsubscribe();
        } catch (error) {
            console.error('[video-player] store unsubscribe failed on unmount', error);
        }
        unsubscribe = null;
    }
});

defineExpose({
    currentTimeSec,
    getMediaElement,
    getVolumeTarget,
    pause,
    paused,
    play,
    playbackRateValue,
    seek,
    setPlaybackRate,
});
</script>

<template>
    <div class="video-player-frame size-full bg-black">
        <video-player ref="playerRef" class="block size-full">
            <custom-video-skin
                class="block size-full"
                :chapters="props.chapters"
                :sponsor-marks="props.sponsorMarks"
            >
                <component
                    :is="isHlsMedia ? 'hlsjs-video' : 'video'"
                    ref="mediaRef"
                    playsinline
                    preload="auto"
                    :crossorigin="crossOrigin ? 'anonymous' : undefined"
                    class="block size-full object-contain"
                    @loadedmetadata="onLoadedMetadata"
                    @play="$emit('play')"
                    @pause="$emit('pause')"
                    @seeking="$emit('seeking')"
                    @seeked="$emit('seeked')"
                    @waiting="$emit('waiting')"
                    @stalled="$emit('stalled')"
                    @playing="$emit('playing')"
                    @canplay="$emit('canplay')"
                    @loadstart="$emit('loadstart')"
                    @timeupdate="$emit('timeupdate')"
                    @ended="$emit('ended')"
                    @error="onMediaError"
                >
                    <track
                        v-for="track in playableCaptions"
                        :key="track.id"
                        :kind="track.kind === 'captions' ? 'captions' : 'subtitles'"
                        :label="trackLabels.get(track.id) ?? track.label"
                        :srclang="track.language ?? undefined"
                        :src="track.src"
                    />
                </component>
            </custom-video-skin>
            <ass-subtitles :track="primaryAssTrack" />
            <ass-subtitles :track="secondaryAssTrack" />
        </video-player>
    </div>
</template>
