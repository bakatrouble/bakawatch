<script setup lang="ts">
    // "Skip segment" (SYNC-259): while the playhead is inside a show-only
    // SponsorBlock segment, a viewer who may control playback can jump to its end.
    // The jump is a normal seek, so the room follows it like any other seek.
    import { selectTime, type VideoPlayerStore } from '@videojs/html';
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import { usePlaybackRights } from '../../../player/playback-rights';
    import {
        type SponsorMark,
        sponsorCategoryLabel,
        sponsorMarkAt,
    } from '../../../player/sponsorblock';
    import { findPlayerStore, seekToAction } from './usePlayerSkin';

    // The current item's segments the room shows (SYNC-259); only `show` ones are skipped by hand.
    const props = withDefaults(defineProps<{ marks?: SponsorMark[] }>(), {
        marks: () => [],
    });

    const rootRef = ref<HTMLSpanElement | null>(null);
    const canControl = usePlaybackRights();
    let store: VideoPlayerStore | null = null;
    let unsubscribe: (() => void) | null = null;
    const currentTime = ref(0);

    const shownMark = computed(() =>
        canControl.value
            ? sponsorMarkAt(
                  props.marks.filter((mark) => mark.mode === 'show'),
                  currentTime.value,
              )
            : null,
    );

    function readState(): void {
        if (!store) {
            return;
        }
        try {
            const time = selectTime(store.state)?.currentTime;
            currentTime.value = Number.isFinite(time) ? (time ?? 0) : 0;
        } catch {
            // Engine mid-rebuild.
        }
    }

    function onSkip(): void {
        const mark = shownMark.value;
        if (mark) {
            seekToAction(store, mark.endSec);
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
    <span ref="rootRef" class="skin-sponsor-skip-root">
        <button
            v-if="shownMark"
            type="button"
            class="skin-sponsor-skip"
            :title="`${sponsorCategoryLabel(shownMark.category)}: skip to the end of the segment`"
            @click="onSkip"
        >
            Skip segment
        </button>
    </span>
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-sponsor-skip {
        @apply shrink-0 cursor-pointer rounded-full bg-white/20 px-3 py-1 text-xs whitespace-nowrap text-white transition-colors hover:bg-white/30;
    }
</style>
