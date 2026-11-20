// Mute button with hover volume popover (vertical slider). Mirrors the // packaged mute button +
volume popover behaviour and styling.
<script setup lang="ts">
    import { selectVolume, type VideoPlayerStore } from '@videojs/html';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import SkinIcon from './SkinIcon';
    import { findPlayerStore, setVolumeAction, toggleMutedAction } from './usePlayerSkin';

    const rootRef = ref<HTMLSpanElement | null>(null);
    let store: VideoPlayerStore | null = null;
    const volume = ref(1);
    const muted = ref(false);
    const popoverOpen = ref(false);
    const dragging = ref(false);
    let unsubscribe: (() => void) | null = null;
    let openTimer: number | null = null;
    let closeTimer: number | null = null;

    function refresh(): void {
        if (!store) {
            return;
        }
        try {
            const vol = selectVolume(store.state);
            volume.value = Number.isFinite(vol?.volume) ? (vol?.volume as number) : 1;
            muted.value = vol?.muted ?? volume.value === 0;
        } catch {
            // Engine mid-rebuild.
        }
    }

    function level(): 'off' | 'low' | 'high' {
        if (muted.value || volume.value === 0) {
            return 'off';
        }
        return volume.value < 0.5 ? 'low' : 'high';
    }

    function onMuteClick(): void {
        toggleMutedAction(store);
    }

    function scheduleOpen(): void {
        if (closeTimer !== null) {
            window.clearTimeout(closeTimer);
            closeTimer = null;
        }
        if (popoverOpen.value || openTimer !== null) {
            return;
        }
        openTimer = window.setTimeout(() => {
            popoverOpen.value = true;
            openTimer = null;
        }, 200);
    }

    function scheduleClose(): void {
        if (openTimer !== null) {
            window.clearTimeout(openTimer);
            openTimer = null;
        }
        if (!popoverOpen.value || closeTimer !== null || dragging.value) {
            return;
        }
        closeTimer = window.setTimeout(() => {
            popoverOpen.value = false;
            closeTimer = null;
        }, 100);
    }

    function sliderPercent(event: PointerEvent): number {
        const track = rootRef.value?.querySelector('.skin-volume-track') as HTMLElement | null;
        if (!track) {
            return volume.value;
        }
        const rect = track.getBoundingClientRect();
        const frac = rect.height > 0 ? 1 - (event.clientY - rect.top) / rect.height : 0;
        return Math.min(1, Math.max(0, frac));
    }

    function onSliderDown(event: PointerEvent): void {
        if (event.button !== 0) {
            return;
        }
        dragging.value = true;
        setVolumeAction(store, sliderPercent(event));
        (event.target as HTMLElement).setPointerCapture?.(event.pointerId);
    }

    function onSliderMove(event: PointerEvent): void {
        if (dragging.value) {
            setVolumeAction(store, sliderPercent(event));
        }
    }

    function onSliderUp(): void {
        dragging.value = false;
    }

    function onSliderKeyDown(event: KeyboardEvent): void {
        let handled = true;
        if (event.key === 'ArrowUp' || event.key === 'ArrowRight') {
            setVolumeAction(store, volume.value + 0.05);
        } else if (event.key === 'ArrowDown' || event.key === 'ArrowLeft') {
            setVolumeAction(store, volume.value - 0.05);
        } else if (event.key === 'Home') {
            setVolumeAction(store, 0);
        } else if (event.key === 'End') {
            setVolumeAction(store, 1);
        } else {
            handled = false;
        }
        if (handled) {
            event.preventDefault();
            event.stopPropagation();
        }
    }

    onMounted(() => {
        store = findPlayerStore(rootRef.value);
        if (store) {
            try {
                unsubscribe = store.subscribe(refresh);
            } catch {
                unsubscribe = null;
            }
        }
        refresh();
    });

    onBeforeUnmount(() => {
        try {
            unsubscribe?.();
        } catch {
            // Already torn down.
        }
        unsubscribe = null;
        if (openTimer !== null) {
            window.clearTimeout(openTimer);
        }
        if (closeTimer !== null) {
            window.clearTimeout(closeTimer);
        }
    });
</script>

<template>
    <span
        ref="rootRef"
        class="group skin-anchor"
        @pointerenter="scheduleOpen"
        @pointerleave="scheduleClose"
    >
        <button
            type="button"
            :aria-label="muted ? 'Unmute' : 'Mute'"
            class="skin-volume-control-button skin-ctrl-btn"
            @click="onMuteClick"
        >
            <skin-icon
                name="volume-off"
                class="skin-btn-icon ease-out"
                :class="level() === 'off' ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
            <skin-icon
                name="volume-low"
                class="skin-btn-icon ease-out"
                :class="level() === 'low' ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
            <skin-icon
                name="volume-high"
                class="skin-btn-icon ease-out"
                :class="level() === 'high' ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
        </button>
        <span
            class="skin-volume-control-popover skin-surface"
            :class="
                popoverOpen ? 'scale-100 opacity-100' : 'pointer-events-none scale-95 opacity-0'
            "
            @pointerenter="scheduleOpen"
            @pointerleave="scheduleClose"
        >
            <span class="skin-volume-control-column">
                <span
                    class="skin-volume-control-slider"
                    role="slider"
                    aria-label="Volume"
                    :aria-valuemin="0"
                    :aria-valuemax="100"
                    :aria-valuenow="Math.round((muted ? 0 : volume) * 100)"
                    :tabindex="0"
                    @pointerdown="onSliderDown"
                    @pointermove="onSliderMove"
                    @pointerup="onSliderUp"
                    @keydown="onSliderKeyDown"
                >
                    <span class="skin-volume-track">
                        <span class="skin-volume-control-rail" />
                        <span
                            class="skin-volume-control-fill"
                            :style="{ height: `${(muted ? 0 : volume) * 100}%` }"
                        />
                    </span>
                    <span
                        class="skin-volume-control-thumb"
                        :style="{ top: `${(1 - (muted ? 0 : volume)) * 100}%` }"
                    />
                </span>
            </span>
        </span>
    </span>
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-volume-control-button {
        @apply cursor-pointer bg-transparent text-inherit hover:bg-skin-surface-hover hover:text-current;
    }

    .skin-volume-control-popover {
        @apply absolute bottom-[calc(100%+12px)] left-1/2 z-50 -translate-x-1/2 rounded-full bg-skin-surface text-white transition-[opacity,scale] duration-150 ease-out;
    }

    .skin-volume-control-column {
        @apply flex flex-col items-center px-0 py-3;
    }

    .skin-volume-control-slider {
        @apply relative flex h-18 w-8 min-w-0 cursor-pointer touch-pan-y items-center justify-center rounded-full outline-none select-none;
    }

    .skin-volume-control-rail {
        @apply pointer-events-none absolute inset-0 rounded-full bg-white/20;
    }

    .skin-volume-control-fill {
        @apply pointer-events-none absolute inset-x-0 bottom-0 min-h-1 rounded-full bg-white;
    }

    .skin-volume-control-thumb {
        @apply absolute top-1/2 left-1/2 z-10 size-3 -translate-1/2 rounded-full bg-white opacity-100 shadow-skin-knob transition-[opacity,height,width,scale] duration-100 ease-out select-none;
    }
</style>
