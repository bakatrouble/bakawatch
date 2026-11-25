// Captions toggle button. Hidden when the store has no caption tracks, // mirroring the packaged
captions button availability.
<script setup lang="ts">
    import { selectTextTrack, type VideoPlayerStore } from '@videojs/html';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import { requestCaptionPick } from '../../../player/caption-choices';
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
        try {
            const text = selectTextTrack(store.state);
            const tracks = (text?.textTrackList ?? []).filter(
                (track) => track.kind === 'captions' || track.kind === 'subtitles',
            );
            available.value = tracks.length > 0;
            active.value =
                text?.subtitlesShowing ?? tracks.some((track) => track.mode === 'showing');
        } catch {
            // Engine mid-rebuild.
        }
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
        <button
            type="button"
            :aria-label="active ? 'Disable captions' : 'Enable captions'"
            class="skin-captions-button skin-ctrl-btn"
            @click="onToggle"
        >
            <skin-icon
                name="captions-off"
                class="skin-btn-icon ease-out"
                :class="active ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
            />
            <skin-icon
                name="captions-on"
                class="skin-btn-icon ease-out"
                :class="active ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
        </button>
        <skin-tooltip :label="active ? 'Disable captions' : 'Enable captions'" shortcut="C" />
    </span>
    <span v-else ref="rootRef" class="hidden" aria-hidden="true" />
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-captions-button {
        @apply cursor-pointer bg-transparent text-inherit hover:bg-skin-surface-hover hover:text-current;
    }
</style>
