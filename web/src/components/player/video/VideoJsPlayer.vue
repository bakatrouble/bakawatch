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
    import type { ChapterMark } from '../../../player/chapters';
    import type { CaptionChoice, StreamChoice } from '../../../player/media-choices';
    import type { SponsorMark } from '../../../player/sponsorblock';
    import { heightForStreamId } from '../../../player/videojs-choices';
    import CustomVideoSkin from '../skin/VideoSkin.vue';
    import { type PlayableMedia, useVideoJsControls } from './useVideoJsControls';
    import { isHlsMime, sourceForLoaded } from './video-source';

    export interface VideoJsPlayerApi {
        play: () => void;
        pause: () => void;
        seek: (targetSec: number) => void;
        setPlaybackRate: (rate: number) => void;
        paused: () => boolean;
        currentTimeSec: () => number;
        playbackRateValue: () => number;
        getMediaElement: () => HTMLVideoElement | null;
    }

    const props = withDefaults(
        defineProps<{
            src: string;
            useHls: boolean;
            playbackRate: number;
            streams?: StreamChoice[];
            captions?: CaptionChoice[];
            streamId?: string | null;
            captionId?: string | null;
            // MIME type for extensionless sources (local-file range route);
            // null leaves source selection exactly as before.
            mimeType?: string | null;
            // Chapters of the item for the seekbar (SYNC-260); empty for none.
            chapters?: ChapterMark[];
            // SponsorBlock segments the room shows on the seekbar (SYNC-259).
            sponsorMarks?: SponsorMark[];
        }>(),
        {
            chapters: () => [],
            sponsorMarks: () => [],
            streams: () => [],
            captions: () => [],
            streamId: null,
            captionId: null,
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
        (e: 'stream-change', id: string | null): void;
        (e: 'caption-change', id: string | null): void;
        (e: 'autoplay-blocked'): void;
    }>();

    // The v10 player element owns the store; the media element (a native
    // video element or hlsjs-video, which forwards the same media API) plays.
    interface HlsJsMedia extends PlayableMedia {
        source: { src: string; type?: string } | null;
    }

    type PlayerElement = HTMLElement & { readonly store: VideoPlayerStore };

    const playerRef = ref<PlayerElement | null>(null);
    const mediaRef = ref<PlayableMedia | null>(null);
    let ready = false;
    let unsubscribe: (() => void) | null = null;
    // Last selection we enforced ourselves, so store updates can tell our
    // pins apart from the user's skin-menu picks (which we adopt + emit).
    let appliedHeight: number | null = null;
    let appliedCaption: string | null = null;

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
        if (props.captionId !== null) {
            return props.captions.find((track) => track.id === props.captionId)?.label ?? null;
        }
        return props.captions.find((track) => track.isDefault)?.label ?? null;
    }

    function captionIdForLabel(label: string): string | null {
        return props.captions.find((track) => track.label === label)?.id ?? null;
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
    // showing track through the store. In-manifest tracks the server did not
    // list are left alone; a skin-menu pick is adopted and emitted.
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
        const wanted = wantedCaptionLabel();
        const showing =
            text.textTrackList.find(
                (track) =>
                    (track.kind === 'captions' || track.kind === 'subtitles') &&
                    track.mode === 'showing',
            ) ?? null;
        try {
            if (showing && showing.label !== appliedCaption && managed.has(showing.label)) {
                appliedCaption = showing.label;
                emit('caption-change', captionIdForLabel(showing.label));
                return;
            }
            if (wanted === appliedCaption) {
                return;
            }
            const entry =
                wanted !== null
                    ? (text.textTrackList.find(
                          (track) =>
                              (track.kind === 'captions' || track.kind === 'subtitles') &&
                              track.label === wanted,
                      ) ?? null)
                    : null;
            if (entry) {
                text.selectSubtitlesTrack(entry.id);
                appliedCaption = wanted;
            } else if (wanted === null && showing && managed.has(showing.label)) {
                text.selectSubtitlesTrack(null);
                appliedCaption = null;
            }
            // A wanted track with no entry yet (cross-origin skipped, or cues
            // still loading) waits for the next store update.
        } catch {
            // Engine mid-rebuild; the next store update retries.
        }
    }

    function onStoreChange(): void {
        syncQuality();
        syncCaptions();
    }

    // The resolved playback engine: the useHls prop (extension-based URLs)
    // plus extensionless proxy URLs whose probed Content-Type is an HLS
    // manifest. The useHls prop now carries the probe's decision.
    const isHlsMedia = ref(props.useHls);

    // Latest request wins: a slow HEAD for an old source never overwrites a newer one.
    let sourceSeq = 0;
    function applySource(src: string): void {
        if (src === '') {
            return;
        }
        const seq = ++sourceSeq;
        void sourceForLoaded(src, props.useHls, props.mimeType).then(async (source) => {
            if (seq !== sourceSeq) {
                return;
            }
            // An HLS manifest behind an extensionless proxy URL needs the hlsjs
            // engine, which native playback cannot handle.
            const hls = props.useHls || isHlsMime(source.type);
            if (hls !== isHlsMedia.value) {
                isHlsMedia.value = hls;
                await nextTick();
                if (seq !== sourceSeq) {
                    return;
                }
            }
            const media = mediaRef.value;
            if (!media) {
                return;
            }
            try {
                if (isHlsMedia.value) {
                    (media as HlsJsMedia).source = { src: source.src, type: source.type };
                } else {
                    (media as HTMLVideoElement).src = source.src;
                }
            } catch {
                // Media mid-rebuild; the next snapshot retries.
            }
        });
    }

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

    onMounted(() => {
        const player = playerRef.value;
        if (player) {
            try {
                unsubscribe = player.store.subscribe(onStoreChange);
            } catch {
                unsubscribe = null;
            }
        }
        applySource(props.src);
    });

    watch(mediaRef, (media) => {
        if (media) {
            applySource(props.src);
        }
    });

    watch(
        () => props.src,
        (next) => applySource(next),
    );

    watch(
        () => props.useHls,
        () => applySource(props.src),
    );

    watch(
        () => props.playbackRate,
        (next) => setPlaybackRate(next),
    );

    watch([() => props.streams, () => props.streamId], () => syncQuality());

    watch([() => props.captions, () => props.captionId], () => {
        appliedCaption = null;
        syncCaptions();
    });

    onBeforeUnmount(() => {
        ready = false;
        sourceSeq += 1;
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
    });
</script>

<template>
    <div class="size-full bg-black">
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
                    @error="$emit('error')"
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
