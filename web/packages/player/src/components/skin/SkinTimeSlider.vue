// Time slider: rail, buffered range, fill, thumb, hover preview bubble // with the pointer time.
Pointer and keyboard input seek through the // player store; ARIA mirrors the packaged slider.
<script setup lang="ts">
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { UiSlider } from '@bakawatch/ui/components/slider/index.ts';
import { type VideoPlayerStore, selectBuffer, selectTime } from '@videojs/html';
import { useElementSize } from '@vueuse/core';
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';

import {
    type ChapterMark,
    previewLabel,
    seekSegments,
    segmentIndexAt,
    segmentStyle,
} from '../../chapters';
import { usePlaybackRights } from '../../playback-rights';
import { scrubbing } from '../../scrubbing';
import {
    type SponsorMark,
    sponsorMarkAt,
    sponsorMarkLabel,
    sponsorMarkStyle,
} from '../../sponsorblock';
import { findPlayerStore, formatTime, seekToAction } from './usePlayerSkin';

// Chapters of the current item: the rail splits into segments at
// their boundaries. Empty (or a single entry) keeps the plain seekbar.
// SponsorBlock segments the room shows: a thin bar along the rail
// in each category's color; the hover legend names the segment under the pointer.
const { chapters: chaptersProp = [], sponsorMarks: sponsorMarksProp = [] } = defineProps<{
    chapters?: ChapterMark[];
    sponsorMarks?: SponsorMark[];
}>();

// The shadcn slider draws the rail, fill and thumb, and handles pointer and
// keys (arrows and Page keys step by 1 s and 10 s, Home and End jump).
// Overlays below sit on the same 6 px track: buffered range, chapter
// segments, SponsorBlock bars and the hover pointer and preview.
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
let unsubscribe: (() => void) | null = null;

// The slider's range; a zero duration keeps it valid until the media loads.
const sliderMax = computed(() => (duration.value > 0 ? duration.value : 1));
const bufferedPercent = computed(() =>
    duration.value > 0 ? Math.min(100, Math.max(0, (bufferedEnd.value / duration.value) * 100)) : 0,
);
const pointerTime = computed(() => pointerPercent.value * duration.value);
const segments = computed(() => seekSegments(chaptersProp, duration.value));
const segmented = computed(() => segments.value.length > 1);
const hoveredSegment = computed(() =>
    pointing.value || dragging.value
        ? segmentIndexAt(segments.value, pointerPercent.value * 100)
        : -1,
);
// The chapter dividers are cut-outs of the rail, not paint: a luminance mask over the track,
// the played range and the buffered overlay, black at each boundary, so the panel shows through
// there. The mask is in pixels from the rail's left edge, one rail height tall (RAIL_PX), so the
// played range (which starts at the same edge) takes the same cut as the full track.
const RAIL_PX = 6;
const railSize = useElementSize(rootRef);
const railWidth = computed(() => `${railSize.width.value}px`);
const dividerMask = computed(() => {
    const width = railSize.width.value;
    if (!segmented.value || width <= 0) {
        return 'none';
    }
    // A boundary at 0:00 is no divider: only the chapters that start after the beginning cut.
    const cuts = segments.value
        .slice(1)
        .filter((segment) => segment.startSec > 0)
        .map((segment) => {
            const x = (segment.startPct / 100) * width + segment.gapStartPx;
            // The 12 x 24 hourglass scaled to the rail: 6 px wide, RAIL_PX tall.
            return `<path transform="translate(${x - 3} 0) scale(0.5 ${RAIL_PX / 24})" d="M0 0 L12 0 Q4 12 12 24 L0 24 Q8 12 0 0 Z"/>`;
        })
        .join('');
    // Mid grey: the cuts are half-opaque (luminance 0.5 in the mask), not holes.
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${RAIL_PX}"><rect width="${width}" height="${RAIL_PX}" fill="#fff"/><g fill="#808080">${cuts}</g></svg>`;
    return `url("data:image/svg+xml,${encodeURIComponent(svg)}")`;
});
const sponsorBars = computed(() =>
    sponsorMarksProp.flatMap((mark) => {
        const style = sponsorMarkStyle(mark, duration.value);
        return style ? [{ key: `${mark.startSec}-${mark.category}`, style }] : [];
    }),
);
// Preview bubble: the sponsor segment under the pointer, then the chapter, then the time.
const previewText = computed(() => {
    const sponsor = sponsorMarkAt(sponsorMarksProp, pointerTime.value);
    if (sponsor) {
        return sponsorMarkLabel(sponsor);
    }
    return previewLabel(
        chaptersProp,
        pointerTime.value,
        formatTime(pointerTime.value, duration.value),
    );
});

function maxBufferedEnd(buffered: [number, number][]): number {
    let end = 0;
    for (const range of buffered) {
        if (Array.isArray(range) && Number.isFinite(range[1])) {
            end = Math.max(end, range[1]);
        }
    }
    return end;
}

function readState(): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    const current = store;
    guarded(
        'SkinTimeSlider.readState:',
        () => {
            const time = selectTime(current.state);
            currentTime.value = Number.isFinite(time?.currentTime) ? (time?.currentTime ?? 0) : 0;
            duration.value = Number.isFinite(time?.duration) ? (time?.duration ?? 0) : 0;
            const buffer = selectBuffer(current.state);
            bufferedEnd.value = maxBufferedEnd((buffer?.buffered ?? []) as [number, number][]);
        },
        undefined,
    );
}

function percentFromEvent(event: PointerEvent | MouseEvent): number {
    const rect = rootRef.value?.getBoundingClientRect();
    const frac = rect && rect.width > 0 ? (event.clientX - rect.left) / rect.width : 0;
    return Math.min(1, Math.max(0, frac));
}

// The slider reports its new value on click, drag and key steps; each one seeks.
function onSeekValue(value: number | number[] | [number, number]): void {
    if (!canControl.value) {
        return;
    }
    seekToAction(store, Array.isArray(value) ? (value[0] ?? 0) : value);
}

function onPointerDown(event: PointerEvent): void {
    if (event.button !== 0 || !canControl.value) {
        return;
    }
    dragging.value = true;
    scrubbing.value = true;
    pointerPercent.value = percentFromEvent(event);
}

function onPointerMove(event: PointerEvent): void {
    pointerPercent.value = percentFromEvent(event);
    pointing.value = true;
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

onMounted(() => {
    store = findPlayerStore(rootRef.value);
    if (store) {
        try {
            unsubscribe = store.subscribe(readState);
        } catch (error) {
            console.error('SkinTimeSlider.subscribeStore:', error);
            unsubscribe = null;
        }
    }
    readState();
});

onBeforeUnmount(() => {
    // Already torn down.
    guarded(
        'SkinTimeSlider.unsubscribeStore:',
        () => {
            unsubscribe?.();
        },
        undefined,
    );
    unsubscribe = null;
});
</script>

<template>
    <div
        ref="rootRef"
        data-testid="skin-seek-slider"
        class="skin-time-slider-root video-controls-time-slider flex h-8 min-w-0 flex-1 touch-pan-y items-center select-none"
        :style="{ '--skin-divider-mask': dividerMask, '--skin-rail-width': railWidth }"
        @pointerdown="onPointerDown"
        @pointermove="onPointerMove"
        @pointerup="onPointerUp"
        @pointerleave="onPointerLeave"
    >
        <ui-slider
            class="h-8"
            aria-label="Seek"
            :model-value="currentTime"
            :min="0"
            :max="sliderMax"
            :step="1"
            :tooltip="false"
            :disabled="!canControl"
            @update:model-value="onSeekValue"
        />
        <div
            class="skin-time-slider-track pointer-events-none absolute inset-x-0 top-1/2 h-1.5 -translate-y-1/2"
        >
            <span
                v-for="segment in segments"
                :key="segment.index"
                class="skin-time-slider-segment pointer-events-none absolute inset-y-0 z-3 rounded-full transition-transform duration-100 ease-out"
                :class="
                    segmented && segment.index === hoveredSegment
                        ? 'skin-time-slider-hovered scale-y-1.6 bg-foreground/10'
                        : ''
                "
                :style="segmentStyle(segment)"
            />
            <span
                class="skin-time-slider-buffered pointer-events-none absolute inset-y-0 left-0 rounded-full bg-foreground/30"
                :style="{ width: `${bufferedPercent}%` }"
            />
            <span
                v-for="bar in sponsorBars"
                :key="bar.key"
                class="skin-time-slider-sponsor pointer-events-none absolute bottom-0 h-[3px] rounded-full"
                :style="bar.style"
            />
        </div>
        <span
            class="skin-time-slider-pointer pointer-events-none absolute top-1/2 size-1 -translate-1/2 rounded-full bg-foreground transition-[opacity,scale] duration-200 ease-out"
            :class="pointing && !dragging ? 'scale-100 opacity-100' : 'scale-50 opacity-0'"
            :style="{ left: `${pointerPercent * 100}%` }"
        />
        <span
            class="skin-time-slider-preview-zone pointer-events-none absolute bottom-full left-0 mb-px h-4 w-full"
            :class="pointing || dragging ? 'opacity-100' : 'opacity-0'"
        >
            <span
                class="skin-time-slider-preview-label absolute bottom-[19px] z-30 -translate-x-1/2 rounded-md frosted px-2 py-1 text-xs whitespace-nowrap text-foreground tabular-nums"
                :style="{ left: `${pointerPercent * 100}%` }"
            >
                {{ previewText }}
            </span>
        </span>
    </div>
</template>
