// Custom video skin root: Vue + Tailwind replacement for the // packaged video skin. The
video-player element owns the store; this div is // the layout container (media-root container
queries are driven by a // ResizeObserver into breakpoint flags). The default slot carries the media
// element from VideoJsPlayer.
<script setup lang="ts">
    import {
        ContainerElement,
        selectControls,
        selectPlayback,
        type VideoPlayerStore,
    } from '@videojs/html';
    import { useEventListener, useMediaQuery, useResizeObserver } from '@vueuse/core';
    import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
    import type { ChapterMark } from '../../../player/chapters';
    import type { SponsorMark } from '../../../player/sponsorblock';
    import SkinCenterControls from './SkinCenterControls.vue';
    import SkinControlBar from './SkinControlBar.vue';
    import SkinFeedback from './SkinFeedback.vue';
    import SkinOverlays from './SkinOverlays.vue';
    import SkinSubtitleStyleDialog from './SkinSubtitleStyleDialog.vue';
    import SkinSubtitles from './SkinSubtitles.vue';
    import type { PlayerHost } from './usePlayerSkin';

    // Chapters of the current item (SYNC-260), drawn on the seekbar; empty for none.
    withDefaults(defineProps<{ chapters?: ChapterMark[]; sponsorMarks?: SponsorMark[] }>(), {
        chapters: () => [],
        sponsorMarks: () => [],
    });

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
    const isFullscreen = ref(false);
    const fullscreenSupported = ref(false);
    // Same initial value (false until mounted) as the previous matchMedia
    // read; reactive afterwards.
    const coarsePointer = useMediaQuery('(pointer: coarse)');

    // Same breakpoint source as the previous ResizeObserver: the root's
    // content width.
    useResizeObserver(rootRef, (entries) => {
        const entry = entries[0];
        if (entry) {
            width.value = entry.contentRect.width;
        }
    });
    useEventListener(rootRef, 'skin:open-subtitle-style', openSubtitleDialog);
    useEventListener(document, 'fullscreenchange', onFullscreenChange);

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
        try {
            return selectControls(store.state) ?? null;
        } catch {
            return null;
        }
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
        try {
            started.value = selectPlayback(store.state)?.started ?? false;
        } catch {
            // Engine mid-rebuild.
        }
    }

    function refreshControls(): void {
        visible.value = controlsState()?.controlsVisible ?? true;
    }

    let storeUnsubscribe: (() => void) | null = null;

    function onFullscreenChange(): void {
        isFullscreen.value = document.fullscreenElement === rootRef.value;
    }

    // Opened from the settings menu's "Subtitle style" row.
    function openSubtitleDialog(): void {
        menuOpen.value = false;
        subtitleDialogOpen.value = true;
    }

    async function toggleFullscreen(): Promise<void> {
        const root = rootRef.value;
        if (!root) {
            return;
        }
        try {
            if (document.fullscreenElement === root) {
                await document.exitFullscreen();
            } else {
                menuOpen.value = false;
                await root.requestFullscreen();
            }
        } catch {
            // Fullscreen unavailable or denied.
        }
    }

    onMounted(() => {
        playerEl.value = (rootRef.value?.closest('video-player') as PlayerHost | null) ?? null;
        const store: VideoPlayerStore | null = playerEl.value?.store ?? null;
        if (store) {
            try {
                storeUnsubscribe = store.subscribe(() => {
                    refreshStarted();
                    refreshControls();
                });
            } catch {
                storeUnsubscribe = null;
            }
        }
        refreshStarted();
        refreshControls();
        try {
            fullscreenSupported.value =
                document.fullscreenEnabled ||
                (document as Document & { webkitFullscreenEnabled?: boolean })
                    .webkitFullscreenEnabled === true;
        } catch {
            fullscreenSupported.value = false;
        }
        const root = rootRef.value;
        if (root) {
            width.value = root.clientWidth;
        }
        show();
    });

    onBeforeUnmount(() => {
        releaseLock?.();
        releaseLock = null;
        try {
            storeUnsubscribe?.();
        } catch {
            // Already torn down.
        }
        storeUnsubscribe = null;
    });

    defineExpose({ toggleFullscreen, menuOpen, visible });
</script>

<template>
    <media-container
        ref="rootRef"
        class="video-skin-root video-skin"
        :class="visible ? '' : 'cursor-none'"
        data-theme="default"
        data-preset="video"
    >
        <slot />
        <!-- Transparent click target over the whole video. Clicks that land here toggle
             playback; the overlays, controls and dialogs above it take their own clicks. -->
        <div data-click-layer class="absolute inset-0 " />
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

<style scoped>
    @reference "../../../style.css";

    .video-skin-root {
        @apply relative size-full overflow-clip bg-black font-[Inter_Variable,Inter,ui-sans-serif,system-ui,sans-serif] text-[13px] leading-normal text-white after:pointer-events-none after:absolute after:inset-0 after:rounded-[inherit] after:border after:border-skin-edge;
    }
</style>
