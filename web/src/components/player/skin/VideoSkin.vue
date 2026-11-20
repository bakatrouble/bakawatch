// Custom video skin root (SYNC-170): Vue + Tailwind replacement for the // packaged video skin. The
video-player element owns the store; this div is // the layout container (media-root container
queries are driven by a // ResizeObserver into breakpoint flags). The default slot carries the media
// element from VideoJsPlayer.
<script setup lang="ts">
    import { selectPlayback, type VideoPlayerStore } from '@videojs/html';
    import { useEventListener, useMediaQuery, useResizeObserver } from '@vueuse/core';
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import SkinCenterControls from './SkinCenterControls.vue';
    import SkinControlBar from './SkinControlBar.vue';
    import SkinFeedback from './SkinFeedback.vue';
    import SkinOverlays from './SkinOverlays.vue';
    import SkinSubtitleStyleDialog from './SkinSubtitleStyleDialog.vue';
    import SkinSubtitles from './SkinSubtitles.vue';
    import type { PlayerHost } from './usePlayerSkin';

    const rootRef = ref<HTMLDivElement | null>(null);
    const playerEl = ref<PlayerHost | null>(null);
    const width = ref(0);
    const visible = ref(true);
    const started = ref(false);
    const menuOpen = ref(false);
    const subtitleDialogOpen = ref(false);
    const isFullscreen = ref(false);
    const fullscreenSupported = ref(false);
    // Same initial value (false until mounted) as the previous matchMedia
    // read; reactive afterwards.
    const coarsePointer = useMediaQuery('(pointer: coarse)');
    let idleTimer: number | null = null;

    // Same breakpoint source as the previous ResizeObserver: the root's
    // content width.
    useResizeObserver(rootRef, (entries) => {
        const entry = entries[0];
        if (entry) {
            width.value = entry.contentRect.width;
        }
    });
    // Same targets as the previous addEventListener calls, removed on
    // unmount by the composable.
    useEventListener(rootRef, 'pointermove', onPointerActivity);
    useEventListener(rootRef, 'pointerdown', onPointerActivity);
    useEventListener(rootRef, 'skin:open-subtitle-style', openSubtitleDialog);
    useEventListener(document, 'fullscreenchange', onFullscreenChange);

    const lt200 = computed(() => width.value < 200);
    const lt240 = computed(() => width.value < 240);
    const lt280 = computed(() => width.value < 280);
    const lt360 = computed(() => width.value < 360);
    const lt384 = computed(() => width.value < 384);
    const lt480 = computed(() => width.value < 480);
    const lt512 = computed(() => width.value < 512);

    function clearIdle(): void {
        if (idleTimer !== null) {
            window.clearTimeout(idleTimer);
            idleTimer = null;
        }
    }

    // Hides the controls and the centre button in the same frame as the pause, with transitions
    // off for that frame, so no part of them is seen fading while the notification appears.
    const snapHidden = ref(false);
    // The controls stay visible while the video is paused: only playback hides them.
    function isPaused(): boolean {
        const store = playerEl.value?.store;
        if (!store) {
            return false;
        }
        try {
            return selectPlayback(store.state)?.paused ?? false;
        } catch {
            return false;
        }
    }

    function hideControls(): void {
        if (isPaused()) {
            return;
        }
        clearIdle();
        snapHidden.value = true;
        visible.value = false;
        requestAnimationFrame(() => {
            snapHidden.value = false;
        });
    }

    function show(): void {
        visible.value = true;
        clearIdle();
        if (isPaused()) {
            return;
        }
        idleTimer = window.setTimeout(() => {
            if (!menuOpen.value && !subtitleDialogOpen.value && !isPaused()) {
                visible.value = false;
            }
            idleTimer = null;
        }, 2000);
    }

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

    let storeUnsubscribe: (() => void) | null = null;

    function onPointerActivity(): void {
        if (!visible.value) {
            visible.value = true;
        }
        show();
    }

    function onFullscreenChange(): void {
        isFullscreen.value = document.fullscreenElement === rootRef.value;
    }

    // Opened from the settings menu's "Subtitle style" row. Keeping the
    // dialog open pins the controls visible, like the settings menu does.
    function openSubtitleDialog(): void {
        menuOpen.value = false;
        subtitleDialogOpen.value = true;
        show();
    }

    function closeSubtitleDialog(): void {
        subtitleDialogOpen.value = false;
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
                storeUnsubscribe = store.subscribe(refreshStarted);
            } catch {
                storeUnsubscribe = null;
            }
        }
        refreshStarted();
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
            show();
        }
    });

    onBeforeUnmount(() => {
        clearIdle();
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
    <div
        ref="rootRef"
        class="video-skin-root video-skin"
        data-theme="default"
        data-preset="video"
        :data-controls-visible="visible || undefined"
    >
        <slot />
        <!-- Transparent click target over the whole video. Clicks that land here toggle
             playback; the overlays, controls and dialogs above it take their own clicks. -->
        <div data-click-layer class="absolute inset-0 z-0" />
        <skin-overlays />
        <skin-subtitles :visible="visible" />
        <skin-subtitle-style-dialog v-if="subtitleDialogOpen" @close="closeSubtitleDialog" />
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
        <skin-feedback
            @poke="show"
            @hide-controls="hideControls"
            @toggle-fullscreen="toggleFullscreen"
        />
    </div>
</template>

<style scoped>
    @reference "../../../style.css";

    .video-skin-root {
        @apply relative isolate size-full overflow-clip bg-black font-[Inter_Variable,Inter,ui-sans-serif,system-ui,sans-serif] text-[13px] leading-normal text-white after:pointer-events-none after:absolute after:inset-0 after:z-10 after:rounded-[inherit] after:border after:border-skin-edge;
    }
</style>
