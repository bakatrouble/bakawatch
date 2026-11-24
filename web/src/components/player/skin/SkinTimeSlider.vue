// Time slider: rail, buffered range, fill, thumb, hover preview bubble // with the pointer time.
Pointer and keyboard input seek through the // player store; ARIA mirrors the packaged slider.
<script setup lang="ts">
    import { selectBuffer, selectTime, type VideoPlayerStore } from '@videojs/html';
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import {
        type ChapterMark,
        coveredWithin,
        previewLabel,
        seekSegments,
        segmentIndexAt,
        segmentStyle,
    } from '../../../player/chapters';
    import { usePlaybackRights } from '../../../player/playback-rights';
    import { scrubbing } from '../../../player/scrubbing';
    import {
        type SponsorMark,
        sponsorMarkAt,
        sponsorMarkLabel,
        sponsorMarkStyle,
    } from '../../../player/sponsorblock';
    import { findPlayerStore, formatTime, seekToAction } from './usePlayerSkin';

    // Chapters of the current item (SYNC-260): the rail splits into segments at
    // their boundaries. Empty (or a single entry) keeps the plain seekbar.
    // SponsorBlock segments the room shows (SYNC-259): a thin bar along the rail
    // in each category's color; the hover legend names the segment under the pointer.
    const props = withDefaults(
        defineProps<{ chapters?: ChapterMark[]; sponsorMarks?: SponsorMark[] }>(),
        {
            chapters: () => [],
            sponsorMarks: () => [],
        },
    );

    const rootRef = ref<HTMLDivElement | null>(null);
    // Seeks are server-gated: viewers without playback rights may not scrub or step.
    const canControl = usePlaybackRights();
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
    const pointerTime = computed(() => pointerPercent.value * duration.value);
    // Playhead in seconds: the drag position while scrubbing, else the media time.
    const displaySeconds = computed(() => (dragging.value ? pointerTime.value : currentTime.value));
    const displayPercent = computed(() =>
        dragging.value ? pointerPercent.value * 100 : fillPercent.value,
    );
    const segments = computed(() => seekSegments(props.chapters, duration.value));
    const segmented = computed(() => segments.value.length > 1);
    const hoveredSegment = computed(() =>
        pointing.value || dragging.value
            ? segmentIndexAt(segments.value, pointerPercent.value * 100)
            : -1,
    );
    const sponsorBars = computed(() =>
        props.sponsorMarks.flatMap((mark) => {
            const style = sponsorMarkStyle(mark, duration.value);
            return style ? [{ key: `${mark.startSec}-${mark.category}`, style }] : [];
        }),
    );
    // Preview bubble: the sponsor segment under the pointer, then the chapter, then the time.
    const previewText = computed(() => {
        const sponsor = sponsorMarkAt(props.sponsorMarks, pointerTime.value);
        if (sponsor) {
            return sponsorMarkLabel(sponsor);
        }
        return previewLabel(
            props.chapters,
            pointerTime.value,
            formatTime(pointerTime.value, duration.value),
        );
    });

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
        if (event.button !== 0 || !canControl.value) {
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
        if (dragging.value && canControl.value) {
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
        if (!canControl.value) {
            return;
        }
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
        class="skin-time-slider-root group video-controls-time-slider"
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
        <div class="skin-slider-track">
            <span
                v-for="segment in segments"
                :key="segment.index"
                class="skin-time-slider-segment"
                :class="{
                    'skin-time-slider-hovered': segmented && segment.index === hoveredSegment,
                }"
                :style="segmentStyle(segment)"
            >
                <span class="skin-time-slider-rail" />
                <span
                    class="skin-time-slider-buffered"
                    :class="segmented ? '' : 'min-w-1'"
                    :style="{ width: `${coveredWithin(segment, bufferedEnd)}%` }"
                />
                <span
                    class="skin-time-slider-fill"
                    :class="segmented ? '' : 'min-w-1'"
                    :style="{ width: `${coveredWithin(segment, displaySeconds)}%` }"
                />
            </span>
            <span
                v-for="bar in sponsorBars"
                :key="bar.key"
                class="skin-time-slider-sponsor"
                :style="bar.style"
            />
        </div>
        <span
            class="skin-time-slider-thumb"
            :class="
                dragging
                    ? 'scale-90 opacity-100'
                    : 'scale-80 opacity-0 group-hover:scale-100 group-hover:opacity-100'
            "
            :style="{ left: `${displayPercent}%` }"
        />
        <span
            class="skin-time-slider-pointer"
            :class="pointing && !dragging ? 'scale-100 opacity-100' : 'scale-50'"
            :style="{ left: `${pointerPercent * 100}%` }"
        />
        <span
            class="skin-time-slider-preview-zone"
            :class="pointing || dragging ? 'opacity-100' : 'opacity-0'"
        >
            <span
                class="skin-time-slider-preview-label"
                :style="{ left: `${pointerPercent * 100}%` }"
                >{{
                    previewText
                }}</span
            >
        </span>
    </div>
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-time-slider-root {
        @apply flex h-8 flex-1 cursor-pointer touch-pan-y items-center justify-center rounded-full outline-none select-none;
    }

    .skin-time-slider-segment {
        @apply pointer-events-none absolute inset-y-0 rounded-full transition-transform duration-100 ease-out;
    }

    .skin-time-slider-segment.skin-time-slider-hovered {
        transform: scaleY(1.6);
    }

    .skin-time-slider-rail {
        @apply pointer-events-none absolute inset-0 rounded-full bg-white/20;
    }

    .skin-time-slider-sponsor {
        @apply pointer-events-none absolute bottom-0 h-[3px] rounded-full;
    }

    .skin-time-slider-buffered {
        @apply pointer-events-none absolute inset-y-0 left-0 rounded-full bg-white/20;
    }

    .skin-time-slider-fill {
        @apply pointer-events-none absolute inset-y-0 left-0 rounded-full bg-white;
    }

    .skin-time-slider-thumb {
        @apply absolute top-1/2 size-3 -translate-1/2 rounded-full bg-white shadow-skin-knob transition-[opacity,height,width,scale] duration-100 ease-out select-none;
    }

    .skin-time-slider-pointer {
        @apply pointer-events-none absolute top-1/2 size-1 -translate-1/2 rounded-full bg-current opacity-0 transition-[opacity,scale] duration-200 ease-out;
    }

    .skin-time-slider-preview-zone {
        @apply pointer-events-none absolute bottom-full left-0 mb-px h-4 w-full;
    }

    .skin-time-slider-preview-label {
        @apply absolute bottom-[19px] -translate-x-1/2 whitespace-nowrap tabular-nums;
    }
</style>
