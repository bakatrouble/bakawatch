// Bar play/pause button (and the big center variant): rest/play/pause // icons with the packaged
state visibility, drawn with the shadcn UiButton.
<script setup lang="ts">
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { type VideoPlayerStore, selectPlayback } from '@videojs/html';
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';

import { usePlaybackRights, useViewerStart } from '../../playback-rights';
import SkinIcon from './SkinIcon';
import SkinTooltip from './SkinTooltip.vue';
import { findPlayerStore, togglePausedAction } from './usePlayerSkin';

const { center: centerProp = false, compact: compactProp = false } = defineProps<{
    center?: boolean;
    compact?: boolean;
}>();

const emit = defineEmits<(e: 'activate') => void>();

// The store lookup walks up from this element, so it stays on the wrapper span, not on the
// component-instance-valued UiButton.
const rootRef = ref<HTMLSpanElement | null>(null);
// v-show, not v-if: the store lookup needs the button element to stay mounted.
const canControl = usePlaybackRights();
const viewerStart = useViewerStart();
// The bar button is for those who may change the room's playback. The centre button is
// also a viewer's start control, shown only while the browser refused the room's autoplay.
const shown = computed(
    () => canControl.value || (centerProp && viewerStart?.available.value === true),
);
let store: VideoPlayerStore | null = null;
const paused = ref(true);
const ended = ref(false);
const started = ref(false);
let unsubscribe: (() => void) | null = null;

// The centre button is a fixed circle with the icon inside it, so the icon keeps a
// ring of padding; the bar button fills its own (small) box.
const iconSize = computed(() => {
    if (!centerProp) {
        return 'size-4.5';
    }
    return compactProp ? 'size-4.5' : 'size-6.75';
});

function refresh(): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    const current = store;
    guarded(
        'SkinPlayButton.refresh:',
        () => {
            const playback = selectPlayback(current.state);
            paused.value = playback?.paused ?? true;
            ended.value = playback?.ended ?? false;
            started.value = playback?.started ?? false;
        },
        undefined,
    );
}

function onClick(): void {
    if (!canControl.value && viewerStart !== null) {
        viewerStart.start();
    } else {
        togglePausedAction(store);
    }
    emit('activate');
}

onMounted(() => {
    store = findPlayerStore(rootRef.value);
    if (store) {
        try {
            unsubscribe = store.subscribe(refresh);
        } catch (error) {
            console.error('SkinPlayButton.subscribeStore:', error);
            unsubscribe = null;
        }
    }
    refresh();
});

onBeforeUnmount(() => {
    // Already torn down.
    guarded(
        'SkinPlayButton.unsubscribeStore:',
        () => {
            unsubscribe?.();
        },
        undefined,
    );
    unsubscribe = null;
});
</script>

<template>
    <span ref="rootRef" v-show="shown" class="group skin-anchor">
        <ui-button
            type="button"
            :aria-label="ended ? 'Replay' : paused ? 'Play' : 'Pause'"
            :data-testid="centerProp && !canControl ? 'viewer-start' : undefined"
            :variant="center ? 'default' : 'ghost'"
            :size="center ? 'default' : 'icon'"
            class="skin-play-button relative shrink-0 touch-manipulation rounded-full [&_svg]:size-full!"
            :class="center ? ['p-0', compact ? 'size-12' : 'size-16'] : ''"
            @click="onClick"
        >
            <skin-icon
                name="restart"
                class="absolute inset-0 m-auto transition-[opacity,scale] duration-150 ease-out"
                :class="[iconSize, ended ? 'scale-100 opacity-100' : 'scale-0 opacity-0']"
            />
            <skin-icon
                name="play"
                class="absolute inset-0 m-auto translate-x-px transition-[opacity,scale] duration-150 ease-out"
                :class="[
                    iconSize,
                    !ended && (!started || paused) ? 'scale-100 opacity-100' : 'scale-0 opacity-0',
                ]"
            />
            <skin-icon
                name="pause"
                class="absolute inset-0 m-auto transition-[opacity,scale] duration-150 ease-out"
                :class="[
                    iconSize,
                    started && !paused && !ended ? 'scale-100 opacity-100' : 'scale-0 opacity-0',
                ]"
            />
        </ui-button>
        <skin-tooltip
            v-if="!center"
            :label="ended ? 'Replay' : paused ? 'Play' : 'Pause'"
            shortcut="Space"
        />
    </span>
</template>
