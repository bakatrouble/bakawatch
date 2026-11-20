// Captions toggle button. Hidden when the store has no caption tracks, // mirroring the packaged
captions button availability.
<script setup lang="ts">
    import { selectTextTrack, type VideoPlayerStore } from '@videojs/html';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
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
</script>

<template>
    <span v-if="available" ref="rootRef" class="group relative inline-flex">
        <button
            type="button"
            :aria-label="active ? 'Disable captions' : 'Enable captions'"
            class="media-button media-captions-button video-controls-captions-button grid h-9 w-9 shrink-0 cursor-pointer touch-manipulation place-items-center rounded-[99px] border-0 bg-transparent p-0 text-inherit outline-2 outline-transparent -outline-offset-2 transition-[background-color,color,outline-offset,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)] select-none hover:bg-[#ffffff1a] hover:text-current focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white active:scale-[0.97]"
            @click="toggleSubtitlesAction(store)"
        >
            <skin-icon
                name="captions-off"
                class="media-button-icon col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)]"
                :class="active ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
            />
            <skin-icon
                name="captions-on"
                class="media-button-icon col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)]"
                :class="active ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
            />
        </button>
        <skin-tooltip :label="active ? 'Disable captions' : 'Enable captions'" shortcut="C" />
    </span>
    <span v-else ref="rootRef" class="hidden" aria-hidden="true" />
</template>
