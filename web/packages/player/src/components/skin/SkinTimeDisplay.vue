// Time displays: current time value plus the remaining/duration toggle // button. Formatting
mirrors the packaged time element. The 'chapter' part shows the title of the chapter playing;
clicking it seeks to the chapter start.
<script setup lang="ts">
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { type VideoPlayerStore, selectBuffer, selectTime } from '@videojs/html';
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';

import { type ChapterMark, chapterIndexAt, chapterLabel } from '../../chapters';
import { findPlayerStore, formatTime, seekToAction } from './usePlayerSkin';

const { chapters: chaptersProp = [] } = defineProps<{
    part: 'current' | 'remaining' | 'chapter';
    chapters?: ChapterMark[];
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

const currentChapter = computed<{ label: string; startSec: number } | null>(() => {
    const index = chapterIndexAt(chaptersProp, currentTime.value);
    const chapter = chaptersProp[index];
    return chapter === undefined
        ? null
        : { label: chapterLabel(chapter, index), startSec: chapter.startSec };
});

function seekChapter(): void {
    const chapter = currentChapter.value;
    if (chapter !== null) {
        seekToAction(store, chapter.startSec);
    }
}

function rangeEndFor(playerStore: VideoPlayerStore, time: ReturnType<typeof selectTime>): number {
    if (Number.isFinite(time?.duration) && (time?.duration ?? 0) > 0) {
        return time?.duration ?? 0;
    }
    try {
        const buffer = selectBuffer(playerStore.state);
        const seekable = (buffer?.seekable ?? []) as [number, number][];
        const last = seekable[seekable.length - 1];
        return last && Number.isFinite(last[1]) && last[1] > 0 ? (last[1] as number) : 0;
    } catch {
        return 0;
    }
}

function refresh(): void {
    if (!store) {
        return;
    }
    try {
        const time = selectTime(store.state);
        currentTime.value = Number.isFinite(time?.currentTime) ? (time?.currentTime ?? 0) : 0;
        duration.value = Number.isFinite(time?.duration) ? (time?.duration ?? 0) : 0;
        rangeEnd.value = rangeEndFor(store, time);
    } catch {
        // Engine mid-rebuild.
    }
}

function toggle(): void {
    showDuration.value = !showDuration.value;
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
});
</script>

<template>
    <span ref="rootRef" class="contents">
        <span v-if="part === 'current'" class="text-sm video-controls-current-time-value">
            {{ formatTime(currentTime, duration) }}
        </span>
        <ui-button
            v-else-if="part === 'chapter'"
            type="button"
            variant="ghost"
            size="sm"
            class="skin-chapter-title max-w-48 min-w-0 truncate rounded-full px-2 text-start"
            :class="currentChapter === null ? 'hidden' : ''"
            :title="currentChapter?.label ?? ''"
            @click="seekChapter"
        >
            {{ currentChapter?.label ?? '' }}
        </ui-button>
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
