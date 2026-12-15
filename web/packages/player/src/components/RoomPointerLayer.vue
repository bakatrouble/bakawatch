<script setup lang="ts">
import { useDevicePrefsStore } from '@bakawatch/shared/stores/device-prefs.ts';
// Shared pointer over the player box: other viewers' markers on
// the picture rect, and this viewer's own hold. Mounted as the box's child,
// so the box is the parent element and receives the pointer events.
import { useElementSize, useEventListener } from '@vueuse/core';
import { computed, onMounted, onScopeDispose, ref, watch } from 'vue';

import { useCursorPointer } from '../composables/useCursorPointer';
import { fromNormalized, pictureRect } from '../cursor-point';
import type { RemotePointerView } from '../stores/room-pointers';

const { native: nativeProp, remotePointers } = defineProps<{
    // False over the YouTube iframe: no pointer is sent or drawn there.
    native: boolean;
    remotePointers: RemotePointerView[];
}>();

const emit = defineEmits<(e: 'cursor-point', active: boolean, x?: number, y?: number) => void>();

const devicePrefs = useDevicePrefsStore();
const rootRef = ref<HTMLElement | null>(null);
const box = ref<HTMLElement | null>(null);
const { width, height } = useElementSize(box);
const video = ref({ height: 0, width: 0 });

// The picture's own size: the box is letterboxed around it, and every
// position maps onto this rect rather than the box.
const picture = computed(() =>
    pictureRect(width.value, height.value, video.value.width, video.value.height),
);

function positionedMarker(pointer: RemotePointerView, rect: ReturnType<typeof pictureRect>) {
    return { ...pointer, ...fromNormalized(pointer, rect) };
}

// The picture is the decoded video, so its size is read from the <video> that draws it. HLS
// renders an <hlsjs-video> wrapper whose <video> lives in its shadow root, and media events
// do not cross that boundary: the listeners go on the inner element itself.
let watchedVideo: HTMLVideoElement | null = null;

function innerVideoOf(host: Element): HTMLVideoElement | null {
    if (host instanceof HTMLVideoElement) {
        return host;
    }
    return host.shadowRoot?.querySelector('video') ?? null;
}

function refreshVideoSize(): void {
    video.value = watchedVideo
        ? { height: watchedVideo.videoHeight, width: watchedVideo.videoWidth }
        : { height: 0, width: 0 };
}

function attachVideo(): void {
    const host = box.value?.querySelector('video, hlsjs-video') ?? null;
    const next = host === null ? null : innerVideoOf(host);
    if (next !== watchedVideo) {
        watchedVideo?.removeEventListener('loadedmetadata', refreshVideoSize);
        watchedVideo?.removeEventListener('resize', refreshVideoSize);
        watchedVideo = next;
        watchedVideo?.addEventListener('loadedmetadata', refreshVideoSize);
        watchedVideo?.addEventListener('resize', refreshVideoSize);
    }
    refreshVideoSize();
}

// The media element is swapped on source changes; find it again when the box's children change.
let mutations: MutationObserver | null = null;
watch(
    box,
    (el) => {
        mutations?.disconnect();
        mutations = null;
        if (el !== null && typeof MutationObserver !== 'undefined') {
            mutations = new MutationObserver(attachVideo);
            mutations.observe(el, { childList: true, subtree: true });
        }
        attachVideo();
    },
    { immediate: true },
);
onScopeDispose(() => {
    mutations?.disconnect();
    watchedVideo?.removeEventListener('loadedmetadata', refreshVideoSize);
    watchedVideo?.removeEventListener('resize', refreshVideoSize);
});

const { local } = useCursorPointer({
    activation: computed(() => devicePrefs.pointerActivation),
    box,
    enabled: computed(() => nativeProp && devicePrefs.pointerSharing),
    keyCode: computed(() => devicePrefs.pointerKey),
    rect: () => picture.value,
    send: (active, x, y) => emit('cursor-point', active, x, y),
});

// The native cursor hides while this viewer holds the pointer over the picture.
watch(local, (point) => {
    box.value?.classList.toggle('cursor-hidden', point !== null);
});

const markers = computed(() =>
    remotePointers.map((pointer) => positionedMarker(pointer, picture.value)),
);
const localMarker = computed(() =>
    local.value === null ? null : fromNormalized(local.value, picture.value),
);

// Only the fullscreen element is shown in fullscreen, and the room box is not inside it.
// The layer then moves into the fullscreen element (Teleport below), so the markers and
// the pointer events stay on screen. An iframe cannot hold children (YouTube), so it is
// excluded: the layer stays where it is and draws nothing there anyway. The target is the
// fullscreen element itself, not the ':fullscreen' selector: Vue resolves a string target
// at mount (when nothing is fullscreen) and only re-resolves when the `to` value changes,
// so toggling `disabled` alone would move the layer to the null target cached at mount.
const fullscreenTarget = ref<Element | null>(null);
function syncFullscreen(): void {
    const element = document.fullscreenElement;
    const room = rootRef.value?.closest('.room-player-box') ?? null;
    fullscreenTarget.value =
        element !== null &&
        !(element instanceof HTMLIFrameElement) &&
        room !== null &&
        room.contains(element)
            ? element
            : null;
}
useEventListener(document, 'fullscreenchange', syncFullscreen);
onMounted(syncFullscreen);

// The box is the parent of the layer where it is drawn: resolved again whenever the layer
// moves (fullscreen enter or exit), once the DOM has moved it.
watch(
    [rootRef, fullscreenTarget],
    ([el]) => {
        box.value = el?.parentElement ?? null;
    },
    { immediate: true, flush: 'post' },
);
</script>

<template>
    <teleport :to="fullscreenTarget ?? undefined" :disabled="fullscreenTarget === null">
        <div ref="rootRef" class="pointer-layer" aria-hidden="true">
            <template v-if="nativeProp">
                <div
                    v-for="marker in markers"
                    :key="marker.userId"
                    class="pointer-marker"
                    :style="{
                        left: `${marker.left}px`,
                        top: `${marker.top}px`,
                        opacity: marker.opacity,
                    }"
                >
                    <span class="pointer-dot" />
                    <span class="pointer-name">{{ marker.name }}</span>
                </div>
                <div
                    v-if="localMarker !== null"
                    class="pointer-marker"
                    :style="{ left: `${localMarker.left}px`, top: `${localMarker.top}px` }"
                >
                    <span class="pointer-dot pointer-dot-local" />
                </div>
            </template>
        </div>
    </teleport>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.pointer-layer {
    @apply pointer-events-none absolute inset-0 z-1 overflow-hidden;
}

/* The marker sits at the point by its dot, not by its whole width: the row is centred
   vertically on the point, and the dot alone is centred horizontally, so the name label
   beside it never shifts the dot off the point. */
.pointer-marker {
    @apply absolute flex items-center gap-1 transition-opacity duration-150;
    translate: 0 -50%;
}

.pointer-dot {
    @apply block size-3 shrink-0 rounded-full border-2 border-white bg-primary shadow;
    translate: -50% 0;
}

.pointer-dot-local {
    @apply bg-white;
}

.pointer-name {
    @apply rounded bg-black/70 px-1.5 py-0.5 text-xs whitespace-nowrap text-white;
}

:global(.cursor-hidden),
:global(.cursor-hidden *) {
    cursor: none;
}
</style>
