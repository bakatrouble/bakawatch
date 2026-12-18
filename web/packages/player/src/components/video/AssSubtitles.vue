<script setup lang="ts">
// Styled subtitle overlay: draws one ASS/SSA track over the video (the primary or the second
// track, given as `track`). WebVTT tracks stay on the native cue path (SkinSubtitles); a null
// track renders nothing.
import { guarded, guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { isSameOriginUrl } from '@bakawatch/shared/utils/wire.ts';
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';

import type { AssRenderer } from '../../ass-renderer';
import type { CaptionChoice } from '../../media-choices';
import { mediaElementIn } from '../../media-element';
import { playerLog } from '../../playerLog';
import { serialized } from '../../sync-queue';

const { track: trackProp = null } = defineProps<{
    track?: CaptionChoice | null;
}>();

const rootRef = ref<HTMLElement | null>(null);
const wanted = computed(() => trackProp);
// The track and its fonts: a change to either rebuilds the engine.
const wantedKey = computed(() => {
    const track = wanted.value;
    return track ? JSON.stringify([track.src, track.fonts]) : null;
});

let renderer: AssRenderer | null = null;
// The id of the track the live engine was created with (what is drawn), for the e2e suite.
const drawnId = ref<string | null>(null);
let media: HTMLVideoElement | null = null;
let rendererKey: string | null = null;
let rendererFonts = 0;
let attachCount = 0;
// Bumped on every change so a slow engine load never attaches to a stale video or track.
let generation = 0;
let observer: MutationObserver | null = null;

function findMedia(): HTMLVideoElement | null {
    return mediaElementIn(rootRef.value) as HTMLVideoElement | null;
}

// JASSUB needs a real HTMLVideoElement (requestVideoFrameCallback). <hlsjs-video> is a
// wrapper whose <video> lives in its shadow root.
function videoElementOf(el: Element): HTMLVideoElement {
    if (el instanceof HTMLVideoElement) {
        return el;
    }
    return el.shadowRoot?.querySelector('video') ?? (el as HTMLVideoElement);
}

async function stopRenderer(): Promise<void> {
    generation += 1;
    const current = renderer;
    renderer = null;
    rendererKey = null;
    drawnId.value = null;
    if (current !== null) {
        playerLog('ass', 'detach', { fonts: rendererFonts });
        // Engine already torn down: the error is logged and the detach carries on.
        await guardedAsync(
            () => current.destroy(),
            (error) => {
                console.error('AssSubtitles.stopRenderer:', error);
            },
        );
    }
}

async function attach(el: HTMLVideoElement, token: number): Promise<void> {
    const track = wanted.value;
    if (track === null || !isSameOriginUrl(track.src)) {
        return;
    }
    // Loaded on first use only, so the WASM engine never ships with other pages.
    const { createAssRenderer } = await import('../../ass-renderer');
    if (token !== generation || media !== el) {
        return;
    }
    // Fonts are fetched by the engine, so only same-origin URLs are passed on, as for the track.
    const fonts = track.fonts.filter((url) => isSameOriginUrl(url));
    renderer = createAssRenderer(videoElementOf(el), track.src, fonts);
    rendererKey = wantedKey.value;
    drawnId.value = track.id;
    rendererFonts = fonts.length;
    // A rebuilt engine clears its canvas: each attach is a possible flicker source.
    playerLog('ass', 'attach', { fonts: rendererFonts, rebuild: attachCount++ > 0 });
}

// Brings the overlay in line with the selection and the current media element: nothing
// while captions are off or a WebVTT track is chosen; otherwise one engine per (video, track).
// One pass at a time: a second pass in the same tick waits for the first, so it never starts
// a second engine on the same video.
async function syncOnce(): Promise<void> {
    const el = findMedia();
    if (el === media && wantedKey.value === rendererKey) {
        return;
    }
    media = el;
    await stopRenderer();
    if (wanted.value !== null && el !== null) {
        await attach(el, generation);
    }
}

const sync = serialized(syncOnce, (error) => console.error('AssSubtitles.sync:', error));

watch(wantedKey, () => void sync());

onMounted(() => {
    void sync();
    // The engine swaps its video element on source changes; re-check when it does.
    const host = rootRef.value?.closest('video-player');
    if (host && typeof MutationObserver !== 'undefined') {
        const mutations = new MutationObserver(() => void sync());
        observer = mutations;
        const observing = guarded(
            'AssSubtitles.observeHost:',
            () => {
                mutations.observe(host, { childList: true, subtree: true });
                return true;
            },
            false,
        );
        if (!observing) {
            observer = null;
        }
    }
});

onBeforeUnmount(() => {
    observer?.disconnect();
    observer = null;
    void stopRenderer();
    media = null;
});
</script>

<template>
    <div
        ref="rootRef"
        class="hidden"
        aria-hidden="true"
        :data-wanted-track="wanted?.id ?? ''"
        :data-drawn-track="drawnId ?? ''"
    />
</template>
