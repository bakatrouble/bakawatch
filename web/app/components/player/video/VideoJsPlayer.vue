/* Video.js v10 wrapper: the default video preset, video-player around our own Vue skin
(skin/VideoSkin.vue, pixel-identical to the packaged video-skin), with hlsjs-video for HLS and a
native video element for progressive sources. The skin already owns the settings menu (quality,
captions, playback rate), so there are no custom control-bar pickers. Emits the playback signals
RoomPlayer maps upward; stream and caption choices from props or the skin menu converge through the
player store. */
<script setup lang="ts">
    import '@videojs/html/media/hlsjs-video';
    import '@videojs/html/video/player';
    import { selectQuality, selectTextTrack, type VideoPlayerStore } from '@videojs/html';
    import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
    import {
        type CaptionSelection,
        captionLabelForSelection,
        DEFAULT_CAPTION_SELECTION,
    } from '../../../player/caption-selection';
    import type { ChapterMark } from '../../../player/chapters';
    import type { CaptionChoice, StreamChoice } from '../../../player/media-choices';
    import type { SponsorMark } from '../../../player/sponsorblock';
    import { heightForStreamId } from '../../../player/videojs-choices';
    import CustomVideoSkin from '../skin/VideoSkin.vue';
    import { type PlayableMedia, useVideoJsControls } from './useVideoJsControls';
    import { type HlsJsMedia, useVideoSource } from './useVideoSource';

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
            chapters: () => [],
            sponsorMarks: () => [],
            streams: () => [],
            captions: () => [],
            streamId: null,
            caption: () => DEFAULT_CAPTION_SELECTION,
            mimeType: null,
        },
    );

    const emit = defineEmits<{
        (e: 'ready'): void;
        (e: 'play'): void;
        (e: 'pause'): void;
        (e: 'seeking'): void;
        (e: 'seeked'): void;
        (e: 'waiting'): void;
        (e: 'stalled'): void;
        (e: 'playing'): void;
        (e: 'canplay'): void;
        (e: 'loadstart'): void;
        (e: 'timeupdate'): void;
        (e: 'ended'): void;
        (e: 'error'): void;
        (e: 'resolving'): void;
        (e: 'stream-change', id: string | null): void;
        (e: 'autoplay-blocked'): void;
    }>();

    // The v10 player element owns the store; the media element (a native
    // video element or hlsjs-video, which forwards the same media API) plays.
    type PlayerElement = HTMLElement & { readonly store: VideoPlayerStore };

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
        } catch {
            return false;
        }
    }

    const playableCaptions = computed(() =>
        props.captions.filter((track) => track.src !== '' && isSameOriginUrl(track.src)),
    );

    function wantedCaptionLabel(): string | null {
        return captionLabelForSelection(props.caption, props.captions);
    }

    function streamIdForHeight(height: number | null | undefined): string | null {
        if (height === null || height === undefined) {
            return null;
        }
        return props.streams.find((stream) => stream.height === height)?.id ?? null;
    }

    // Pin the engine rendition matching the chosen stream (auto releases the
    // pin so ABR decides again). A skin-menu pick made while our props say
    // otherwise is adopted and emitted so the room persists the preference.
    function syncQuality(): void {
        const player = playerRef.value;
        if (!player || !isHlsMedia.value) {
            return;
        }
        let quality: ReturnType<typeof selectQuality>;
        try {
            quality = selectQuality(player.store.state);
        } catch {
            return;
        }
        if (!quality || quality.videoRenditionList.length === 0) {
            return;
        }
        const wanted = heightForStreamId(props.streams, props.streamId);
        const selected = quality.videoRenditionList.find((rendition) => rendition.selected) ?? null;
        try {
            if (selected && selected.height !== appliedHeight) {
                appliedHeight = selected.height ?? null;
                emit('stream-change', streamIdForHeight(selected.height));
                return;
            }
            if (wanted === appliedHeight) {
                return;
            }
            const match =
                wanted !== null
                    ? (quality.videoRenditionList.find(
                          (rendition) => rendition.height === wanted,
                      ) ?? null)
                    : null;
            quality.selectVideoRendition(match ? match.id : 'auto');
            appliedHeight = wanted;
        } catch {
            // Engine mid-rebuild; the next store update retries.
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
    function syncCaptions(): void {
        const player = playerRef.value;
        if (!player || props.captions.length === 0) {
            return;
        }
        let text: ReturnType<typeof selectTextTrack>;
        try {
            text = selectTextTrack(player.store.state);
        } catch {
            return;
        }
        if (!text) {
            return;
        }
        const managed = new Set(props.captions.map((track) => track.label));
        const isCaptionTrack = (track: { kind: string }) =>
            track.kind === 'captions' || track.kind === 'subtitles';
        const showing =
            text.textTrackList.find(
                (track) =>
                    isCaptionTrack(track) && track.mode === 'showing' && managed.has(track.label),
            ) ?? null;
        const wanted = wantedCaptionLabel();
        if (wanted === (showing?.label ?? null)) {
            return;
        }
        const entry =
            wanted !== null
                ? (text.textTrackList.find(
                      (track) => isCaptionTrack(track) && track.label === wanted,
                  ) ?? null)
                : null;
        try {
            if (showing !== null) {
                // Replace the wrong managed track, or clear it when off.
                text.selectSubtitlesTrack(entry ? entry.id : null);
            } else if (entry) {
                text.selectSubtitlesTrack(entry.id);
            }
            // Otherwise the wanted track has no entry yet; the next store
            // update retries.
        } catch {
            // Engine mid-rebuild; the next store update retries.
        }
    }

    function onStoreChange(): void {
        syncQuality();
        syncCaptions();
    }

    // Source loading (engine flip, CORS mode and its fallback) lives in
    // useVideoSource; the skin's store updates stay here.
    const { isHlsMedia, crossOrigin, applySource, onMediaError, cancel } = useVideoSource({
        src: () => props.src,
        useHls: () => props.useHls,
        mimeType: () => props.mimeType,
        media: () => mediaRef.value,
        onError: () => emit('error'),
        onResolving: () => emit('resolving'),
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
            } catch {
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

    watch(
        () => props.src,
        () => applySource(),
    );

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
            } catch {
                // Already torn down.
            }
            unsubscribe = null;
        }
    });

    defineExpose({
        play,
        pause,
        seek,
        setPlaybackRate,
        paused,
        currentTimeSec,
        playbackRateValue,
        getMediaElement,
        getVolumeTarget,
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
                        :label="track.label"
                        :srclang="track.language ?? undefined"
                        :src="track.src"
                    >
                </component>
            </custom-video-skin>
        </video-player>
    </div>
</template>
