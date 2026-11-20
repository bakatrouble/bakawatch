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
        class="group relative inline-flex"
        @pointerenter="scheduleOpen"
        @pointerleave="scheduleClose"
    >
        <button
            type="button"
            :aria-label="muted ? 'Unmute' : 'Mute'"
            class="media-button media-mute-button video-controls-volume-button grid h-9 w-9 shrink-0 cursor-pointer touch-manipulation place-items-center rounded-[99px] border-0 bg-transparent p-0 text-inherit outline-2 outline-transparent -outline-offset-2 transition-[background-color,color,outline-offset,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)] select-none hover:bg-[#ffffff1a] hover:text-current focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white active:scale-[0.97]"
            @click="onMuteClick"
        >
            <skin-icon
                name="volume-off"
                class="media-button-icon col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)]"
                :class="level() === 'off' ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
            <skin-icon
                name="volume-low"
                class="media-button-icon col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)]"
                :class="level() === 'low' ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
            <skin-icon
                name="volume-high"
                class="media-button-icon col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)]"
                :class="level() === 'high' ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
        </button>
        <span
            class="media-volume-popover absolute bottom-[calc(100%+12px)] left-1/2 z-50 -translate-x-1/2 rounded-[99px] bg-[#ffffff1a] text-white shadow-[0_0_0_1px_#0000001a,0_1px_3px_0_#00000026,0_1px_2px_-1px_#00000026] backdrop-blur-[16px] backdrop-saturate-[125%] transition-[opacity,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)]"
            :class="
                popoverOpen ? 'scale-100 opacity-100' : 'pointer-events-none scale-95 opacity-0'
            "
            @pointerenter="scheduleOpen"
            @pointerleave="scheduleClose"
        >
            <span class="flex flex-col items-center px-0 py-3">
                <span
                    class="media-slider media-volume-slider relative flex h-[72px] w-8 min-w-0 cursor-pointer touch-pan-y items-center justify-center rounded-full outline-none select-none"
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
                    <span
                        class="skin-volume-track media-slider-track relative h-full w-1 rounded-full"
                    >
                        <span
                            class="pointer-events-none absolute inset-0 rounded-full bg-white/20"
                        />
                        <span
                            class="pointer-events-none absolute inset-x-0 bottom-0 min-h-1 rounded-full bg-white"
                            :style="{ height: `${(muted ? 0 : volume) * 100}%` }"
                        />
                    </span>
                    <span
                        class="media-slider-thumb absolute left-1/2 top-1/2 z-10 h-3 w-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white opacity-100 shadow-[0_0_0_1px_#0000001a,0_1px_3px_0_#00000059,0_1px_2px_-1px_#00000059] transition-[opacity,height,width,scale] duration-100 ease-[cubic-bezier(0,0,0.2,1)] select-none"
                        :style="{ top: `${(1 - (muted ? 0 : volume)) * 100}%` }"
                    />
                </span>
            </span>
        </span>
    </span>
</template>
