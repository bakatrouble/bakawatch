// Bar play/pause button (and the big center variant): rest/play/pause // icons with the packaged
state visibility, drawn with the shadcn Button.
<script setup lang="ts">
    import { selectPlayback, type VideoPlayerStore } from '@videojs/html';
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { usePlaybackRights } from '../../../player/playback-rights';
    import SkinIcon from './SkinIcon';
    import SkinTooltip from './SkinTooltip.vue';
    import { findPlayerStore, type PlayerHost, togglePausedAction } from './usePlayerSkin';

    const props = withDefaults(defineProps<{ center?: boolean; compact?: boolean }>(), {
        center: false,
        compact: false,
    });

    const emit = defineEmits<(e: 'activate') => void>();

    // The store lookup walks up from this element, so it stays on the wrapper span, not on the
    // component-instance-valued Button.
    const rootRef = ref<HTMLSpanElement | null>(null);
    // v-show, not v-if: the store lookup needs the button element to stay mounted.
    const canControl = usePlaybackRights();
    let store: VideoPlayerStore | null = null;
    const paused = ref(true);
    const ended = ref(false);
    const started = ref(false);
    let unsubscribe: (() => void) | null = null;

    const iconSize = computed(() => (props.center && !props.compact ? 'size-6.75' : 'size-4.5'));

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
    <span ref="rootRef" v-show="canControl" class="group skin-anchor">
        <ui-button
            type="button"
            :aria-label="ended ? 'Replay' : paused ? 'Play' : 'Pause'"
            :variant="center ? 'default' : 'ghost'"
            :size="center ? 'default' : 'icon'"
            class="skin-play-button relative shrink-0 touch-manipulation rounded-full [&_svg]:size-full!"
            :class="center ? ['h-auto rounded-full', compact ? 'p-3' : 'p-4'] : ''"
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
