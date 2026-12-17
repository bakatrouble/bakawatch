// Captions toggle button. Hidden when the store has no caption tracks, // mirroring the packaged
captions button availability.
<script setup lang="ts">
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { type VideoPlayerStore, selectTextTrack } from '@videojs/html';
import { onBeforeUnmount, onMounted, ref } from 'vue';

import { requestCaptionPick } from '../../caption-choices';
import SkinIcon from './SkinIcon';
import SkinTooltip from './SkinTooltip.vue';
import { findPlayerStore, toggleSubtitlesAction } from './usePlayerSkin';

const rootRef = ref<HTMLSpanElement | null>(null);
let store: VideoPlayerStore | null = null;
const active = ref(false);
const available = ref(false);
let unsubscribe: (() => void) | null = null;

function refresh(): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    const current = store;
    guarded(
        'SkinCaptionsButton.refresh:',
        () => {
            const text = selectTextTrack(current.state);
            const tracks = (text?.textTrackList ?? []).filter(
                (track) => track.kind === 'captions' || track.kind === 'subtitles',
            );
            available.value = tracks.length > 0;
            active.value =
                text?.subtitlesShowing ?? tracks.some((track) => track.mode === 'showing');
        },
        undefined,
    );
}

onMounted(() => {
    store = findPlayerStore(rootRef.value);
    if (store) {
        try {
            unsubscribe = store.subscribe(refresh);
        } catch (error) {
            console.error('SkinCaptionsButton.subscribeStore:', error);
            unsubscribe = null;
        }
    }
    refresh();
});

onBeforeUnmount(() => {
    // Already torn down.
    guarded(
        'SkinCaptionsButton.unsubscribeStore:',
        () => {
            unsubscribe?.();
        },
        undefined,
    );
    unsubscribe = null;
});

// The store action keeps the media element's own captions (the YouTube
// IFrame bridge) responding; the pick lets the views record the choice.
function onToggle(): void {
    const next = active.value;
    toggleSubtitlesAction(store);
    requestCaptionPick(next ? { kind: 'off' } : { kind: 'on' });
}
</script>

<template>
    <span v-if="available" ref="rootRef" class="group skin-anchor">
        <ui-button
            type="button"
            variant="ghost"
            size="icon"
            :aria-label="active ? 'Disable captions' : 'Enable captions'"
            data-testid="skin-captions-toggle"
            class="relative rounded-full [&_svg]:size-full!"
            @click="onToggle"
        >
            <skin-icon
                name="captions-off"
                class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150 ease-out"
                :class="active ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
            />
            <skin-icon
                name="captions-on"
                class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150 ease-out"
                :class="active ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
        </ui-button>
        <skin-tooltip :label="active ? 'Disable captions' : 'Enable captions'" shortcut="C" />
    </span>
    <span v-else ref="rootRef" class="hidden" aria-hidden="true" />
</template>
