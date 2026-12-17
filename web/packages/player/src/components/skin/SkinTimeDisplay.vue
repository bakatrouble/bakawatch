// Time displays: current time value plus the remaining/duration toggle // button. Formatting
mirrors the packaged time element.
<script setup lang="ts">
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { type VideoPlayerStore, selectBuffer, selectTime } from '@videojs/html';
import { onBeforeUnmount, onMounted, ref } from 'vue';

import { findPlayerStore, formatTime } from './usePlayerSkin';

defineProps<{
    part: 'current' | 'remaining';
}>();
// Wraps the part so the store lookup has an element to start from; `contents` keeps the
// part's own box as the flex item of the caller.
const rootRef = ref<HTMLSpanElement | null>(null);
let store: VideoPlayerStore | null = null;
const currentTime = ref(0);
const duration = ref(0);
const rangeEnd = ref(0);
const showDuration = ref(false);
let unsubscribe: (() => void) | null = null;

function rangeEndFor(playerStore: VideoPlayerStore, time: ReturnType<typeof selectTime>): number {
    if (Number.isFinite(time?.duration) && (time?.duration ?? 0) > 0) {
        return time?.duration ?? 0;
    }
    return guarded(
        'SkinTimeDisplay.rangeEndFor:',
        () => {
            const buffer = selectBuffer(playerStore.state);
            const seekable = (buffer?.seekable ?? []) as [number, number][];
            const last = seekable[seekable.length - 1];
            return last && Number.isFinite(last[1]) && last[1] > 0 ? (last[1] as number) : 0;
        },
        0,
    );
}

function refresh(): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    const current = store;
    guarded(
        'SkinTimeDisplay.refresh:',
        () => {
            const time = selectTime(current.state);
            currentTime.value = Number.isFinite(time?.currentTime) ? (time?.currentTime ?? 0) : 0;
            duration.value = Number.isFinite(time?.duration) ? (time?.duration ?? 0) : 0;
            rangeEnd.value = rangeEndFor(current, time);
        },
        undefined,
    );
}

function toggle(): void {
    showDuration.value = !showDuration.value;
}

onMounted(() => {
    store = findPlayerStore(rootRef.value);
    if (store) {
        try {
            unsubscribe = store.subscribe(refresh);
        } catch (error) {
            console.error('SkinTimeDisplay.subscribeStore:', error);
            unsubscribe = null;
        }
    }
    refresh();
});

onBeforeUnmount(() => {
    // Already torn down.
    guarded(
        'SkinTimeDisplay.unsubscribeStore:',
        () => {
            unsubscribe?.();
        },
        undefined,
    );
    unsubscribe = null;
});
</script>

<template>
    <span ref="rootRef" class="contents">
        <span v-if="part === 'current'" class="text-sm video-controls-current-time-value">
            {{ formatTime(currentTime, duration) }}
        </span>
        <ui-button
            v-else
            type="button"
            variant="ghost"
            size="sm"
            class="rounded-full px-2 text-sm video-controls-remaining-time-value"
            :aria-label="showDuration ? 'Show remaining time' : 'Show duration'"
            @click="toggle"
        >
            {{
                showDuration
                    ? formatTime(rangeEnd, rangeEnd)
                    : formatTime(currentTime - rangeEnd, rangeEnd)
            }}
        </ui-button>
    </span>
</template>
