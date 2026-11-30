<script setup lang="ts">
    // The room stage: the player slot plus the ambient glow. Ambient light
    // samples a 16×9 copy of the current frame at ~5 fps and draws it blurred
    // behind the stage (a ring around the picture) and, fainter and masked away
    // from the picture, inside the letterbox bars. Nothing is drawn while the
    // setting is off, the tab is hidden or the video is paused (the last frame
    // stays); sources whose pixels cannot be read (YouTube iframes, cross-origin
    // direct items without CORS) keep the glow off. The fullscreen element is
    // the player's own skin, which sits inside this stage, so fullscreen shows
    // no glow.
    import { useMediaQuery } from '@vueuse/core';
    import { storeToRefs } from 'pinia';
    import { onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from 'vue';
    import { useDevicePrefsStore } from '../../stores/device-prefs';
    import {
        AMBIENT_SAMPLE_HEIGHT,
        AMBIENT_SAMPLE_WIDTH,
        canReadSource,
        frameHasLight,
        readFramePixels,
        sampleDue,
        shouldSampleFrame,
    } from './ambient-light';

    /** Opacity of the glow ring around the stage, and of the glow in the bars. */
    const OUTER_OPACITY = 0.5;
    const BARS_OPACITY = 0.35;
    /** How often the sampler looks at the element, its source and playback. */
    const STATE_POLL_MS = 200;
    /** Cross-fade between two samples, so the glow never flickers. */
    const FADE_MS = 600;

    const props = defineProps<{
        /** The active media element, or null (YouTube iframes have none). */
        getMediaElement: () => HTMLVideoElement | null;
        /** The current item: a change resets the glow and samples a new frame. */
        itemId?: string | null;
    }>();

    const { ambientLight } = storeToRefs(useDevicePrefsStore());
    const reducedMotion = useMediaQuery('(prefers-reduced-motion: reduce)');

    // Two stacked layers per glow: the new sample fades in over the old one.
    const outerA = useTemplateRef<HTMLCanvasElement>('outerA');
    const outerB = useTemplateRef<HTMLCanvasElement>('outerB');
    const barsA = useTemplateRef<HTMLCanvasElement>('barsA');
    const barsB = useTemplateRef<HTMLCanvasElement>('barsB');

    // true while a sampled frame is on screen (the glow's own switch).
    const active = ref(false);
    // Which of the two layers is in front.
    const front = ref(0);
    let timer: number | null = null;
    let video: HTMLVideoElement | null = null;
    // Item plus source: a new key means a new picture, so the glow restarts.
    let sourceKey = '';
    // A source whose pixels threw SecurityError: no glow for it, no retries.
    let blockedKey: string | null = null;
    // The source the last still was taken from (reduced motion: one per source).
    let sampledKey: string | null = null;
    let lastSampleAt = 0;
    // A seek, a new item or the setting coming on: draw the next readable frame
    // even while paused.
    let sampleSoon = false;
    let scratch: HTMLCanvasElement | null = null;

    function pairs(): [HTMLCanvasElement | null, HTMLCanvasElement | null][] {
        return [
            [outerA.value, outerB.value],
            [barsA.value, barsB.value],
        ];
    }

    function keyOf(element: HTMLVideoElement): string {
        return `${props.itemId ?? ''}|${element.currentSrc}`;
    }

    function clearLayer(canvas: HTMLCanvasElement | null): void {
        canvas?.getContext('2d')?.clearRect(0, 0, AMBIENT_SAMPLE_WIDTH, AMBIENT_SAMPLE_HEIGHT);
    }

    function resetGlow(): void {
        active.value = false;
        sampledKey = null;
        lastSampleAt = 0;
        for (const [first, second] of pairs()) {
            clearLayer(first);
            clearLayer(second);
        }
    }

    function scratchCanvas(): HTMLCanvasElement {
        if (scratch === null) {
            scratch = document.createElement('canvas');
            scratch.width = AMBIENT_SAMPLE_WIDTH;
            scratch.height = AMBIENT_SAMPLE_HEIGHT;
        }
        return scratch;
    }

    function readable(element: HTMLVideoElement): boolean {
        return (
            blockedKey !== keyOf(element) &&
            element.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA &&
            element.videoWidth > 0 &&
            canReadSource(element.currentSrc, element.crossOrigin, window.location.origin)
        );
    }

    /** Draw the current frame: downscale it, read it back (the taint check), and
     *  put the pixels into the hidden layer of both glows, then bring it to front. */
    function drawFrame(element: HTMLVideoElement, key: string): void {
        const canvas = scratchCanvas();
        const context = canvas.getContext('2d', { willReadFrequently: true });
        if (context === null) {
            return;
        }
        try {
            context.drawImage(element, 0, 0, AMBIENT_SAMPLE_WIDTH, AMBIENT_SAMPLE_HEIGHT);
        } catch {
            // Media mid-rebuild; the next poll retries.
            return;
        }
        const pixels = readFramePixels(context, AMBIENT_SAMPLE_WIDTH, AMBIENT_SAMPLE_HEIGHT);
        if (pixels === null) {
            // Tainted canvas: the browser refused the read for this source.
            blockedKey = key;
            active.value = false;
            return;
        }
        sampledKey = key;
        lastSampleAt = Date.now();
        if (!frameHasLight(pixels)) {
            active.value = false;
            return;
        }
        const next = front.value === 0 ? 1 : 0;
        for (const pair of pairs()) {
            const layer = pair[next];
            layer
                ?.getContext('2d')
                ?.drawImage(canvas, 0, 0, AMBIENT_SAMPLE_WIDTH, AMBIENT_SAMPLE_HEIGHT);
        }
        front.value = next;
        active.value = true;
    }

    function onMediaEvent(): void {
        sampleSoon = true;
    }

    function bind(element: HTMLVideoElement | null): void {
        if (video !== null && video !== element) {
            video.removeEventListener('seeked', onMediaEvent);
            video.removeEventListener('loadedmetadata', onMediaEvent);
            video.removeEventListener('emptied', onMediaEvent);
            video.removeEventListener('play', onMediaEvent);
        }
        video = element;
        if (element !== null) {
            element.addEventListener('seeked', onMediaEvent);
            element.addEventListener('loadedmetadata', onMediaEvent);
            element.addEventListener('emptied', onMediaEvent);
            element.addEventListener('play', onMediaEvent);
        }
    }

    function tick(): void {
        const element = props.getMediaElement();
        if (element !== video) {
            bind(element);
            sampleSoon = true;
        }
        if (!ambientLight.value || element === null) {
            if (active.value) {
                resetGlow();
            }
            return;
        }
        const key = keyOf(element);
        if (key !== sourceKey) {
            sourceKey = key;
            resetGlow();
            sampleSoon = true;
        }
        if (blockedKey === key) {
            return;
        }
        if (!readable(element)) {
            if (active.value) {
                resetGlow();
            }
            return;
        }
        const playing = shouldSampleFrame({
            enabled: ambientLight.value,
            visible: document.visibilityState === 'visible',
            paused: element.paused,
            readable: true,
        });
        const due = sampleDue(Date.now() - lastSampleAt, reducedMotion.value, sampledKey === key);
        if (sampleSoon || (playing && due)) {
            sampleSoon = false;
            drawFrame(element, key);
        }
    }

    function start(): void {
        if (timer !== null) {
            return;
        }
        tick();
        timer = window.setInterval(tick, STATE_POLL_MS);
    }

    function stop(): void {
        if (timer === null) {
            return;
        }
        window.clearInterval(timer);
        timer = null;
    }

    /** Inline opacity of one glow layer: the front one shows, at the layer's
     *  strength, while a sampled frame is on screen. */
    function layerOpacity(index: number, strength: number): number {
        return active.value && front.value === index ? strength : 0;
    }

    watch(ambientLight, (enabled) => {
        if (enabled) {
            start();
        } else {
            stop();
            resetGlow();
        }
    });

    watch(
        () => props.itemId,
        () => {
            resetGlow();
            sampleSoon = true;
        },
    );

    onMounted(() => {
        if (ambientLight.value) {
            start();
        }
    });

    onBeforeUnmount(() => {
        stop();
        bind(null);
        scratch = null;
    });
</script>

<template>
    <div class="room-stage-frame">
        <div
            v-if="ambientLight"
            class="room-ambient room-ambient-outer"
            aria-hidden="true"
            data-ambient="outer"
        >
            <canvas
                ref="outerA"
                class="room-ambient-layer"
                :width="AMBIENT_SAMPLE_WIDTH"
                :height="AMBIENT_SAMPLE_HEIGHT"
                :style="{
                    opacity: layerOpacity(0, OUTER_OPACITY),
                    transitionDuration: reducedMotion ? '0s' : `${FADE_MS}ms`,
                }"
            />
            <canvas
                ref="outerB"
                class="room-ambient-layer"
                :width="AMBIENT_SAMPLE_WIDTH"
                :height="AMBIENT_SAMPLE_HEIGHT"
                :style="{
                    opacity: layerOpacity(1, OUTER_OPACITY),
                    transitionDuration: reducedMotion ? '0s' : `${FADE_MS}ms`,
                }"
            />
        </div>
        <section
            class="room-stage"
            data-testid="room-player"
            aria-label="player"
            :data-ambient="ambientLight ? 'on' : 'off'"
        >
            <div
                v-if="ambientLight"
                class="room-ambient room-ambient-bars"
                aria-hidden="true"
                data-ambient="bars"
            >
                <canvas
                    ref="barsA"
                    class="room-ambient-layer"
                    :width="AMBIENT_SAMPLE_WIDTH"
                    :height="AMBIENT_SAMPLE_HEIGHT"
                    :style="{
                        opacity: layerOpacity(0, BARS_OPACITY),
                        transitionDuration: reducedMotion ? '0s' : `${FADE_MS}ms`,
                    }"
                />
                <canvas
                    ref="barsB"
                    class="room-ambient-layer"
                    :width="AMBIENT_SAMPLE_WIDTH"
                    :height="AMBIENT_SAMPLE_HEIGHT"
                    :style="{
                        opacity: layerOpacity(1, BARS_OPACITY),
                        transitionDuration: reducedMotion ? '0s' : `${FADE_MS}ms`,
                    }"
                />
            </div>
            <slot />
        </section>
    </div>
</template>

<style scoped>
    @reference "../../style.css";

    .room-stage-frame {
        @apply relative flex min-h-0 min-w-0 flex-1 flex-col;
    }

    /* Both glows are a blurred, saturated upscale of the sampled 16×9 frame. */
    .room-ambient {
        @apply pointer-events-none absolute;
        filter: blur(2.25rem) saturate(1.3);
    }

    /* The ring: it starts outside the stage so it bleeds onto the page while the
       stage itself (opaque, above it) stays clean for the bars glow. */
    .room-ambient-outer {
        inset: -1.75rem;
        z-index: 0;
    }

    /* Inside the stage, behind the video: only the letterbox bars show it, faded
       near the picture so the bars stay dark next to the video's edges. */
    .room-ambient-bars {
        @apply inset-0;
        z-index: 0;
        mask-image: radial-gradient(ellipse 80% 80% at 50% 50%, transparent 55%, black 100%);
    }

    .room-ambient-layer {
        @apply absolute inset-0 size-full;
        transition-property: opacity;
        transition-timing-function: ease-out;
    }
</style>
