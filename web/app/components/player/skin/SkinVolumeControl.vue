// Mute button with hover volume popover (vertical slider). Mirrors the // packaged mute button +
volume popover behaviour. The slider is the shadcn Slider; its keys are taken here (0.05 a step) //
so the window shortcuts do not also change the volume.
<script setup lang="ts">
    import { selectVolume, type VideoPlayerStore } from '@videojs/html';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { Slider as UiSlider } from '@/components/ui/slider';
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

    // The slider works in 0-100; the store takes 0-1.
    const sliderValue = (): number => (muted.value ? 0 : volume.value) * 100;

    function onMuteClick(): void {
        toggleMutedAction(store);
    }

    function onVolumeChange(value: number | number[] | [number, number]): void {
        const next = Array.isArray(value) ? (value[0] ?? 0) : value;
        setVolumeAction(store, next / 100);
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

    // Capture phase on the slider: the arrow and Home/End keys are handled here and stop before
    // the slider's own keyboard handling and the window shortcuts see them.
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
        <ui-button
            type="button"
            variant="ghost"
            size="icon"
            :aria-label="muted ? 'Unmute' : 'Mute'"
            data-testid="skin-mute-button"
            class="relative rounded-full [&_svg]:size-full!"
            @click="onMuteClick"
        >
            <skin-icon
                name="volume-off"
                class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150 ease-out"
                :class="level() === 'off' ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
            <skin-icon
                name="volume-low"
                class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150 ease-out"
                :class="level() === 'low' ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
            <skin-icon
                name="volume-high"
                class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150 ease-out"
                :class="level() === 'high' ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
        </ui-button>
        <span
            class="absolute bottom-[calc(100%+12px)] left-1/2 -translate-x-1/2 rounded-full border frosted text-popover-foreground shadow-md transition-[opacity,scale] duration-150 ease-out"
            :class="
                popoverOpen ? 'scale-100 opacity-100' : 'pointer-events-none scale-95 opacity-0'
            "
            @pointerenter="scheduleOpen"
            @pointerleave="scheduleClose"
        >
            <span
                class="skin-volume-slider flex flex-col items-center px-3.5 py-3"
                data-testid="skin-volume-slider"
            >
                <ui-slider
                    vertical
                    :min="0"
                    :max="100"
                    :step="5"
                    :tooltip="false"
                    :height="144"
                    :model-value="sliderValue()"
                    aria-label="Volume"
                    class="min-h-0"
                    @update:model-value="onVolumeChange"
                    @keydown.capture="onSliderKeyDown"
                    @pointerdown="dragging = true"
                    @pointerup="dragging = false"
                />
            </span>
        </span>
    </span>
</template>
