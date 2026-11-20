// Time slider: rail, buffered range, fill, thumb, hover preview bubble // with the pointer time.
Pointer and keyboard input seek through the // player store; ARIA mirrors the packaged slider.
<script setup lang="ts">
    import { selectBuffer, selectTime, type VideoPlayerStore } from '@videojs/html';
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import { scrubbing } from '../../../player/scrubbing';
    import { findPlayerStore, formatTime, seekToAction } from './usePlayerSkin';

    const rootRef = ref<HTMLDivElement | null>(null);
    let store: VideoPlayerStore | null = null;
    const currentTime = ref(0);
    const duration = ref(0);
    const bufferedEnd = ref(0);
    const dragging = ref(false);
    const pointing = ref(false);
    const pointerPercent = ref(0);
    const focused = ref(false);
    let unsubscribe: (() => void) | null = null;

    const fillPercent = computed(() =>
        duration.value > 0
            ? Math.min(100, Math.max(0, (currentTime.value / duration.value) * 100))
            : 0,
    );
    const bufferPercent = computed(() =>
        duration.value > 0
            ? Math.min(100, Math.max(0, (bufferedEnd.value / duration.value) * 100))
            : 0,
    );
    const pointerTime = computed(() => pointerPercent.value * duration.value);

    function readState(): void {
        if (!store) {
            return;
        }
        try {
            const time = selectTime(store.state);
            currentTime.value = Number.isFinite(time?.currentTime) ? (time?.currentTime ?? 0) : 0;
            duration.value = Number.isFinite(time?.duration) ? (time?.duration ?? 0) : 0;
            const buffer = selectBuffer(store.state);
            let end = 0;
            for (const range of (buffer?.buffered ?? []) as Array<[number, number]>) {
                if (Array.isArray(range) && Number.isFinite(range[1])) {
                    end = Math.max(end, range[1]);
                }
            }
            bufferedEnd.value = end;
        } catch {
            // Engine mid-rebuild.
        }
    }

    function percentFromEvent(event: PointerEvent | MouseEvent): number {
        const track = rootRef.value?.querySelector('.skin-slider-track') as HTMLElement | null;
        const rect = (track ?? (rootRef.value as HTMLElement)).getBoundingClientRect();
        const frac = rect.width > 0 ? (event.clientX - rect.left) / rect.width : 0;
        return Math.min(1, Math.max(0, frac));
    }

    function onPointerDown(event: PointerEvent): void {
        if (event.button !== 0) {
            return;
        }
        dragging.value = true;
        scrubbing.value = true;
        pointerPercent.value = percentFromEvent(event);
        seekToAction(store, pointerPercent.value * duration.value);
        (event.target as HTMLElement).setPointerCapture?.(event.pointerId);
    }

    function onPointerMove(event: PointerEvent): void {
        pointerPercent.value = percentFromEvent(event);
        pointing.value = true;
        if (dragging.value) {
            seekToAction(store, pointerPercent.value * duration.value);
        }
    }

    function onPointerUp(event: PointerEvent): void {
        dragging.value = false;
        scrubbing.value = false;
        pointerPercent.value = percentFromEvent(event);
    }

    function onPointerLeave(): void {
        pointing.value = false;
        if (!dragging.value) {
            pointerPercent.value = 0;
        }
    }

    function onKeyDown(event: KeyboardEvent): void {
        let handled = true;
        if (event.key === 'ArrowRight' || event.key === 'ArrowUp') {
            seekToAction(store, currentTime.value + 1);
        } else if (event.key === 'ArrowLeft' || event.key === 'ArrowDown') {
            seekToAction(store, currentTime.value - 1);
        } else if (event.key === 'PageUp') {
            seekToAction(store, currentTime.value + 10);
        } else if (event.key === 'PageDown') {
            seekToAction(store, currentTime.value - 10);
        } else if (event.key === 'Home') {
            seekToAction(store, 0);
        } else if (event.key === 'End') {
            seekToAction(store, duration.value);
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
                unsubscribe = store.subscribe(readState);
            } catch {
                unsubscribe = null;
            }
        }
        readState();
    });

    onBeforeUnmount(() => {
        try {
            unsubscribe?.();
        } catch {
            // Already torn down.
        }
        unsubscribe = null;
    });
</script>

<template>
    <div
        ref="rootRef"
        class="media-slider media-time-slider video-controls-time-slider group relative flex h-8 min-w-[72px] flex-1 cursor-pointer touch-pan-y items-center justify-center rounded-full outline-none select-none"
        role="slider"
        aria-label="Seek"
        :aria-valuemin="0"
        :aria-valuemax="Math.round(duration)"
        :aria-valuenow="Math.round(currentTime)"
        :aria-valuetext="`${formatTime(currentTime, duration)} of ${formatTime(duration, duration)}`"
        :tabindex="0"
        @pointerdown="onPointerDown"
        @pointermove="onPointerMove"
        @pointerup="onPointerUp"
        @pointerleave="onPointerLeave"
        @keydown="onKeyDown"
        @focus="focused = true"
        @blur="focused = false"
    >
        <div class="skin-slider-track media-slider-track relative h-1 w-full rounded-full">
            <span class="pointer-events-none absolute inset-0 rounded-full bg-white/20" />
            <span
                class="media-slider-buffer pointer-events-none absolute inset-y-0 left-0 min-w-1 rounded-full bg-white/20"
                :style="{ width: `${bufferPercent}%` }"
            />
            <span
                class="media-slider-fill pointer-events-none absolute inset-y-0 left-0 min-w-1 rounded-full bg-white"
                :style="{ width: `${dragging ? pointerPercent * 100 : fillPercent}%` }"
            />
        </div>
        <span
            class="media-slider-thumb absolute top-1/2 z-10 h-3 w-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white shadow-[0_0_0_1px_#0000001a,0_1px_3px_0_#00000059,0_1px_2px_-1px_#00000059] transition-[opacity,height,width,scale] duration-100 ease-out select-none"
            :class="
                dragging
                    ? 'scale-90 opacity-100'
                    : 'scale-[.8] opacity-0 group-hover:scale-100 group-hover:opacity-100'
            "
            :style="{ left: `${dragging ? pointerPercent * 100 : fillPercent}%` }"
        />
        <span
            class="pointer-events-none absolute top-1/2 z-[1] h-1 w-1 -translate-x-1/2 -translate-y-1/2 rounded-full bg-current opacity-0 transition-[opacity,scale] duration-200 ease-out"
            :class="pointing && !dragging ? 'scale-100 opacity-100' : 'scale-50'"
            :style="{ left: `${pointerPercent * 100}%` }"
        />
        <span
            class="media-slider-preview pointer-events-none absolute bottom-full left-0 z-20 mb-[1px] h-4 w-full"
            :class="pointing || dragging ? 'opacity-100' : 'opacity-0'"
        >
            <span
                class="media-time-slider-preview-content absolute bottom-[19px] -translate-x-1/2 whitespace-nowrap tabular-nums"
                :style="{ left: `${pointerPercent * 100}%` }"
                >{{
                    formatTime(pointerTime, duration)
                }}</span
            >
        </span>
    </div>
</template>
