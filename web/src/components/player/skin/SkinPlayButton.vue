// Bar play/pause button (and the big center variant): rest/play/pause // icons with the packaged
state visibility, Tailwind styled.
<script setup lang="ts">
    import { selectPlayback, type VideoPlayerStore } from '@videojs/html';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import { usePlaybackRights } from '../../../player/playback-rights';
    import SkinIcon from './SkinIcon';
    import SkinTooltip from './SkinTooltip.vue';
    import { findPlayerStore, type PlayerHost, togglePausedAction } from './usePlayerSkin';

    withDefaults(defineProps<{ center?: boolean; compact?: boolean }>(), {
        center: false,
        compact: false,
    });

    const emit = defineEmits<(e: 'activate') => void>();

    const rootRef = ref<HTMLButtonElement | null>(null);
    // v-show, not v-if: the store lookup needs the button element to stay mounted.
    const canControl = usePlaybackRights();
    let store: VideoPlayerStore | null = null;
    const paused = ref(true);
    const ended = ref(false);
    const started = ref(false);
    let unsubscribe: (() => void) | null = null;

    function refresh(): void {
        if (!store) {
            return;
        }
        try {
            const playback = selectPlayback(store.state);
            paused.value = playback?.paused ?? true;
            ended.value = playback?.ended ?? false;
            started.value = playback?.started ?? false;
        } catch {
            // Engine mid-rebuild.
        }
    }

    function onClick(): void {
        togglePausedAction(store);
        emit('activate');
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
    <span v-show="canControl" class="group skin-anchor">
        <button
            ref="rootRef"
            type="button"
            :aria-label="ended ? 'Replay' : paused ? 'Play' : 'Pause'"
            class="skin-play-button"
            :class="
                center
                    ? [
                          'h-auto w-auto rounded-full bg-white text-black hover:bg-skin-hover-solid',
                          compact ? 'p-3' : 'p-4',
                      ]
                    : 'h-9 w-9 p-0 bg-transparent text-inherit outline-2 outline-transparent -outline-offset-2 hover:bg-skin-surface-hover hover:text-current'
            "
            @click="onClick"
        >
            <skin-icon
                name="restart"
                class="skin-play-icon"
                :class="[
                    center && !compact ? 'size-6.75' : 'size-4.5',
                    ended ? 'scale-100 opacity-100' : 'scale-0 opacity-0',
                ]"
            />
            <skin-icon
                name="play"
                class="skin-play-icon translate-x-px"
                :class="[
                    center && !compact ? 'size-6.75' : 'size-4.5',
                    !ended && (!started || paused) ? 'scale-100 opacity-100' : 'scale-0 opacity-0',
                ]"
            />
            <skin-icon
                name="pause"
                class="skin-play-icon"
                :class="[
                    center && !compact ? 'size-6.75' : 'size-4.5',
                    started && !paused && !ended ? 'scale-100 opacity-100' : 'scale-0 opacity-0',
                ]"
            />
        </button>
        <skin-tooltip
            v-if="!center"
            :label="ended ? 'Replay' : paused ? 'Play' : 'Pause'"
            shortcut="Space"
        />
    </span>
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-play-button {
        @apply grid shrink-0 cursor-pointer touch-manipulation place-items-center rounded-full border-0 transition-[background-color,color,outline-offset,scale] duration-150 ease-out select-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white active:scale-97;
    }
</style>
