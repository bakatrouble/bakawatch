// Custom video skin root: Vue + Tailwind replacement for the // packaged video skin. The
video-player element owns the store; this div is // the layout container (media-root container
queries are driven by a // ResizeObserver into breakpoint flags). The default slot carries the media
// element from VideoJsPlayer.
<script setup lang="ts">
import { guarded, guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import {
    ContainerElement,
    type VideoPlayerStore,
    selectControls,
    selectPlayback,
} from '@videojs/html';
import { useEventListener, useFullscreen, useMediaQuery, useResizeObserver } from '@vueuse/core';
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';

import type { ChapterMark } from '../../chapters';
import type { SponsorMark } from '../../sponsorblock';
import SkinCenterControls from './SkinCenterControls.vue';
import SkinControlBar from './SkinControlBar.vue';
import SkinFeedback from './SkinFeedback.vue';
import SkinOverlays from './SkinOverlays.vue';
import SkinSubtitles from './SkinSubtitles.vue';
import SkinSubtitleStyleDialog from './SkinSubtitleStyleDialog.vue';
import type { PlayerHost } from './usePlayerSkin';

// Chapters of the current item, drawn on the seekbar; empty for none.
const { chapters = [], sponsorMarks = [] } = defineProps<{
    chapters?: ChapterMark[];
    sponsorMarks?: SponsorMark[];
}>();

// The library's container: it registers with the player, and its controls feature tracks
// pointer activity and the idle timer, publishing controlsVisible in the store.
if (!customElements.get('media-container')) {
    customElements.define('media-container', ContainerElement);
}

const rootRef = ref<HTMLElement | null>(null);
const playerEl = ref<PlayerHost | null>(null);
const width = ref(0);
// Mirrors the store's controlsVisible (library controls feature).
const visible = ref(true);
const started = ref(false);
const menuOpen = ref(false);
const subtitleDialogOpen = ref(false);
const { isFullscreen, toggle: toggleRootFullscreen } = useFullscreen(rootRef);
const fullscreenSupported = ref(false);
// Same initial value (false until mounted) as the previous matchMedia
// read; reactive afterwards.
const coarsePointer = useMediaQuery('(pointer: coarse)');

// Same breakpoint source as the previous ResizeObserver: the root's
// content width.
useResizeObserver(rootRef, (entries) => {
    const [entry] = entries;
    if (entry) {
        width.value = entry.contentRect.width;
    }
});
useEventListener(rootRef, 'skin:open-subtitle-style', openSubtitleDialog);

const lt200 = computed(() => width.value < 200);
const lt240 = computed(() => width.value < 240);
const lt280 = computed(() => width.value < 280);
const lt360 = computed(() => width.value < 360);
const lt384 = computed(() => width.value < 384);
const lt480 = computed(() => width.value < 480);
const lt512 = computed(() => width.value < 512);

function controlsState() {
    const store = playerEl.value?.store;
    if (!store) {
        return null;
    }
    return guarded(
        'VideoSkin.controlsState:',
        () => {
            return selectControls(store.state) ?? null;
        },
        null,
    );
}

// Hides the controls and the centre button in the same frame as the pause, with transitions
// off for that frame, so no part of them is seen fading while the notification appears.
// While paused the library keeps the controls visible, so this only hides them while playing.
const snapHidden = ref(false);
function hideControls(): void {
    snapHidden.value = true;
    controlsState()?.toggleControls(false);
    requestAnimationFrame(() => {
        snapHidden.value = false;
    });
}

function show(): void {
    controlsState()?.toggleControls(true);
}

// A single touch tap shows or hides the controls.
function toggleControlsTap(): void {
    if (visible.value) {
        hideControls();
    } else {
        show();
    }
}

// The settings menu and the subtitle dialog keep the controls visible through a library
// lock, released when they close.
let releaseLock: (() => void) | null = null;
function syncLock(): void {
    const wanted = menuOpen.value || subtitleDialogOpen.value;
    if (wanted && releaseLock === null) {
        releaseLock = controlsState()?.requestControlsLock() ?? null;
    } else if (!wanted && releaseLock !== null) {
        releaseLock();
        releaseLock = null;
    }
}
watch([menuOpen, subtitleDialogOpen], syncLock);

function refreshStarted(): void {
    const store = playerEl.value?.store;
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    guarded(
        'VideoSkin.refreshStarted:',
        () => {
            started.value = selectPlayback(store.state)?.started ?? false;
        },
        undefined,
    );
}

function refreshControls(): void {
    visible.value = controlsState()?.controlsVisible ?? true;
}

let storeUnsubscribe: (() => void) | null = null;

// Opened from the settings menu's "Subtitle style" row.
function openSubtitleDialog(): void {
    menuOpen.value = false;
    subtitleDialogOpen.value = true;
}

async function toggleFullscreen(): Promise<void> {
    if (!rootRef.value) {
        return;
    }
    // Fullscreen unavailable or denied: the error is logged and the skin stays as it is.
    await guardedAsync(
        async () => {
            if (!isFullscreen.value) {
                menuOpen.value = false;
            }
            await toggleRootFullscreen();
        },
        (error) => {
            console.error('VideoSkin.toggleFullscreen:', error);
        },
    );
}

function subscribeStore(store: VideoPlayerStore): void {
    storeUnsubscribe = guarded(
        'VideoSkin.subscribeStore:',
        () =>
            store.subscribe(() => {
                refreshStarted();
                refreshControls();
            }),
        null,
    );
}

function detectFullscreenSupport(): void {
    fullscreenSupported.value = guarded(
        'VideoSkin.detectFullscreenSupport:',
        () =>
            document.fullscreenEnabled ||
            (document as Document & { webkitFullscreenEnabled?: boolean })
                .webkitFullscreenEnabled === true,
        false,
    );
}

function syncInitialState(): void {
    refreshStarted();
    refreshControls();
    detectFullscreenSupport();
}

onMounted(() => {
    playerEl.value = (rootRef.value?.closest('video-player') as PlayerHost | null) ?? null;
    const store: VideoPlayerStore | null = playerEl.value?.store ?? null;
    if (store) {
        subscribeStore(store);
    }
    syncInitialState();
    const root = rootRef.value;
    if (root) {
        width.value = root.clientWidth;
    }
    show();
});

onBeforeUnmount(() => {
    releaseLock?.();
    releaseLock = null;
    // Already torn down.
    guarded(
        'VideoSkin.unsubscribeStore:',
        () => {
            storeUnsubscribe?.();
        },
        undefined,
    );
    storeUnsubscribe = null;
});

defineExpose({ menuOpen, toggleFullscreen, visible });
</script>

<template>
    <media-container
        ref="rootRef"
        class="video-skin-root relative video-skin size-full overflow-clip bg-black font-sans text-sm leading-normal text-foreground after:pointer-events-none after:absolute after:inset-0 after:rounded-[inherit] after:border after:border-border"
        :class="visible ? '' : 'cursor-none'"
        data-theme="default"
        data-preset="video"
    >
        <slot />
        <!-- Transparent click target over the whole video. Clicks that land here toggle
             playback; the overlays, controls and dialogs above it take their own clicks. -->
        <div data-click-layer class="absolute inset-0" />
        <skin-overlays />
        <section
            class="video-controls"
            aria-label="Media player"
            :class="snapHidden ? '[&_*]:transition-none!' : ''"
        >
            <skin-center-controls
                :visible="visible"
                :menu-open="menuOpen"
                :coarse="coarsePointer"
                :compact="lt360"
            />
            <skin-control-bar
                :chapters="chapters"
                :sponsor-marks="sponsorMarks"
                :visible="visible"
                :started="started"
                :narrow="lt512"
                :lt240="lt240"
                :lt384="lt384"
                :lt360="lt360"
                :lt200="lt200"
                :lt280="lt280"
                :lt480="lt480"
                :fullscreen-supported="fullscreenSupported"
                :is-fullscreen="isFullscreen"
                @toggle-fullscreen="toggleFullscreen"
                @menu-open="menuOpen = $event"
                @poke="show"
            />
        </section>
        <!-- After the controls, so the control bar scrim does not paint over the cues (pointer-events none). -->
        <skin-subtitles :visible="visible" />
        <skin-subtitle-style-dialog v-model:open="subtitleDialogOpen" />
        <skin-feedback
            @poke="show"
            @hide-controls="hideControls"
            @toggle-controls="toggleControlsTap"
            @toggle-fullscreen="toggleFullscreen"
        />
    </media-container>
</template>
