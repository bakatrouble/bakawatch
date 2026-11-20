// Bar play/pause button (and the big center variant): rest/play/pause // icons with the packaged
state visibility, Tailwind styled.
<script setup lang="ts">
    import { selectPlayback, type VideoPlayerStore } from '@videojs/html';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import SkinIcon from './SkinIcon';
    import SkinTooltip from './SkinTooltip.vue';
    import { findPlayerStore, type PlayerHost, togglePausedAction } from './usePlayerSkin';

    withDefaults(defineProps<{ center?: boolean; compact?: boolean }>(), {
        center: false,
        compact: false,
    });

    const emit = defineEmits<(e: 'activate') => void>();

    const rootRef = ref<HTMLButtonElement | null>(null);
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
    <span class="group relative inline-flex">
        <button
            ref="rootRef"
            type="button"
            :aria-label="ended ? 'Replay' : paused ? 'Play' : 'Pause'"
            class="media-button media-play-button grid shrink-0 cursor-pointer touch-manipulation place-items-center rounded-[99px] border-0 p-0 transition-[background-color,color,outline-offset,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)] select-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white active:scale-[0.97]"
            :class="
                center
                    ? [
                          'h-auto w-auto rounded-full bg-white text-black hover:bg-[#d9d9d9]',
                          compact ? 'p-3' : 'p-4',
                      ]
                    : 'h-9 w-9 bg-transparent text-inherit outline-2 outline-transparent -outline-offset-2 hover:bg-[#ffffff1a] hover:text-current'
            "
            @click="onClick"
        >
            <skin-icon
                name="restart"
                class="media-button-icon media-play-button-restart-icon col-start-1 row-start-1 block drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)]"
                :class="[
                    center && !compact ? 'h-[27px] w-[27px]' : 'h-[18px] w-[18px]',
                    ended ? 'scale-100 opacity-100' : 'scale-0 opacity-0',
                ]"
            />
            <skin-icon
                name="play"
                class="media-button-icon media-play-button-play-icon col-start-1 row-start-1 block translate-x-[1px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)]"
                :class="[
                    center && !compact ? 'h-[27px] w-[27px]' : 'h-[18px] w-[18px]',
                    !ended && (!started || paused) ? 'scale-100 opacity-100' : 'scale-0 opacity-0',
                ]"
            />
            <skin-icon
                name="pause"
                class="media-button-icon media-play-button-pause-icon col-start-1 row-start-1 block drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)]"
                :class="[
                    center && !compact ? 'h-[27px] w-[27px]' : 'h-[18px] w-[18px]',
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
