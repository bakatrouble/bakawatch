// Center play / seek cluster. On fine pointers only the big play button // shows (and only before
playback starts); on coarse pointers the seek // buttons join it once started. Mirrors the packaged
visibility rules.
<script setup lang="ts">
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { type VideoPlayerStore, selectPlayback } from '@videojs/html';
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';

import { useViewerStart } from '../../playback-rights';
import SkinIcon from './SkinIcon';
import SkinPlayButton from './SkinPlayButton.vue';
import { SEEK_STEP, findPlayerStore, seekByAction } from './usePlayerSkin';

const { coarse: coarseProp = false, compact = false } = defineProps<{
    visible?: boolean;
    menuOpen?: boolean;
    coarse?: boolean;
    compact?: boolean;
}>();

const rootRef = ref<HTMLDivElement | null>(null);
let store: VideoPlayerStore | null = null;
const started = ref(false);
const buffering = ref(false);
let unsubscribe: (() => void) | null = null;

function refresh(): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    const current = store;
    guarded(
        'SkinCenterControls.refresh:',
        () => {
            const playback = selectPlayback(current.state);
            started.value = playback?.started ?? false;
            buffering.value = playback?.waiting ?? false;
        },
        undefined,
    );
}

// The big play button is shown only until the first playback starts; afterwards the centre
// carries no white button (pause and resume are shown by the translucent notification).
// A viewer whose autoplay the browser refused gets the big button as its start control.
const viewerStart = useViewerStart();
const showPlay = computed(
    () => !started.value || coarseProp || viewerStart?.available.value === true,
);

// Centre cluster shows while the play button is wanted and the video is not buffering.
const centerShown = computed(() => showPlay.value && !buffering.value);

function seekBackward(): void {
    seekByAction(store, -SEEK_STEP);
}

function seekForward(): void {
    seekByAction(store, SEEK_STEP);
}

onMounted(() => {
    store = findPlayerStore(rootRef.value);
    if (store) {
        try {
            unsubscribe = store.subscribe(refresh);
        } catch (error) {
            console.error('SkinCenterControls.subscribeStore:', error);
            unsubscribe = null;
        }
    }
    refresh();
});

onBeforeUnmount(() => {
    // Already torn down.
    guarded(
        'SkinCenterControls.unsubscribeStore:',
        () => {
            unsubscribe?.();
        },
        undefined,
    );
    unsubscribe = null;
});
</script>

<template>
    <div ref="rootRef" class="contents">
        <div
            class="skin-center-controls-cluster pointer-events-none absolute top-1/2 left-1/2 flex -translate-1/2 items-center gap-6 transition-[filter,opacity,scale] duration-50 ease-out"
            :class="
                centerShown
                    ? 'opacity-100 scale-100'
                    : 'scale-95 opacity-0 pointer-fine:duration-150 pointer-fine:blur-sm'
            "
        >
            <ui-button
                v-if="coarse"
                type="button"
                variant="secondary"
                size="icon"
                aria-label="Seek backward 10 seconds"
                class="pointer-events-auto backdrop-blur-sm [&_svg]:size-full!"
                @click="seekBackward"
            >
                <span class="relative grid">
                    <skin-icon name="seek" class="block size-4.5 -scale-x-100" />
                    <span
                        class="absolute -bottom-0.75 -left-px text-[9px] font-medium tracking-tighter tabular-nums"
                    >
                        10
                    </span>
                </span>
            </ui-button>
            <skin-play-button
                center
                :compact="compact"
                :class="centerShown ? 'pointer-events-auto' : 'pointer-events-none'"
            />
            <ui-button
                v-if="coarse"
                type="button"
                variant="secondary"
                size="icon"
                aria-label="Seek forward 10 seconds"
                class="pointer-events-auto backdrop-blur-sm [&_svg]:size-full!"
                @click="seekForward"
            >
                <span class="relative grid">
                    <skin-icon name="seek" class="block size-4.5" />
                    <span
                        class="absolute -right-px bottom-[-3px] text-[9px] font-medium tracking-tighter tabular-nums"
                    >
                        10
                    </span>
                </span>
            </ui-button>
        </div>
    </div>
</template>
