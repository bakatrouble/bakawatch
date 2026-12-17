// "Skip segment": while the playhead is inside a show-only // SponsorBlock segment, a viewer who
may control playback can jump to its end. // The jump is a normal seek, so the room follows it like
any other seek.
<script setup lang="ts">
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { type VideoPlayerStore, selectTime } from '@videojs/html';
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';

import { usePlaybackRights } from '../../playback-rights';
import { type SponsorMark, sponsorCategoryLabel, sponsorMarkAt } from '../../sponsorblock';
import { findPlayerStore, seekToAction } from './usePlayerSkin';

// The current item's segments the room shows; only `show` ones are skipped by hand.
const { marks: marksProp = [] } = defineProps<{ marks?: SponsorMark[] }>();

const rootRef = ref<HTMLSpanElement | null>(null);
const canControl = usePlaybackRights();
let store: VideoPlayerStore | null = null;
let unsubscribe: (() => void) | null = null;
const currentTime = ref(0);

const shownMark = computed(() =>
    canControl.value
        ? sponsorMarkAt(
              marksProp.filter((mark) => mark.mode === 'show'),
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
    } catch (error) {
        console.error('SkinSponsorSkip.readState:', error);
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
        } catch (error) {
            console.error('SkinSponsorSkip.subscribeStore:', error);
            unsubscribe = null;
        }
    }
    readState();
});

onBeforeUnmount(() => {
    try {
        unsubscribe?.();
    } catch (error) {
        console.error('SkinSponsorSkip.unsubscribeStore:', error);
        // Already torn down.
    }
    unsubscribe = null;
});
</script>

<template>
    <span ref="rootRef" class="contents">
        <ui-button
            v-if="shownMark"
            type="button"
            variant="secondary"
            size="sm"
            class="relative rounded-full text-xs"
            data-testid="skin-skip-segment"
            :title="`${sponsorCategoryLabel(shownMark.category)}: skip to the end of the segment`"
            @click="onSkip"
        >
            Skip segment
        </ui-button>
    </span>
</template>
