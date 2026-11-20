// Time displays: current time value plus the remaining/duration toggle // button. Formatting
mirrors the packaged time element.
<script setup lang="ts">
    import { selectBuffer, selectTime, type VideoPlayerStore } from '@videojs/html';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import { findPlayerStore, formatTime } from './usePlayerSkin';

    defineProps<{ part: 'current' | 'remaining' }>();
    const rootRef = ref<HTMLElement | null>(null);
    let store: VideoPlayerStore | null = null;
    const currentTime = ref(0);
    const duration = ref(0);
    const rangeEnd = ref(0);
    const showDuration = ref(false);
    let unsubscribe: (() => void) | null = null;

    function refresh(): void {
        if (!store) {
            return;
        }
        try {
            const time = selectTime(store.state);
            currentTime.value = Number.isFinite(time?.currentTime) ? (time?.currentTime ?? 0) : 0;
            duration.value = Number.isFinite(time?.duration) ? (time?.duration ?? 0) : 0;
            if (Number.isFinite(time?.duration) && (time?.duration ?? 0) > 0) {
                rangeEnd.value = time?.duration ?? 0;
            } else {
                try {
                    const buffer = selectBuffer(store.state);
                    const seekable = (buffer?.seekable ?? []) as Array<[number, number]>;
                    const last = seekable[seekable.length - 1];
                    rangeEnd.value =
                        last && Number.isFinite(last[1]) && last[1] > 0 ? (last[1] as number) : 0;
                } catch {
                    rangeEnd.value = 0;
                }
            }
        } catch {
            // Engine mid-rebuild.
        }
    }

    function toggle(): void {
        showDuration.value = !showDuration.value;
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
    <span
        v-if="part === 'current'"
        ref="rootRef"
        class="video-controls-current-time-value tabular-nums"
        >{{
            formatTime(currentTime, duration)
        }}</span
    >
    <button
        v-else
        ref="rootRef"
        type="button"
        class="video-controls-remaining-time-value cursor-pointer rounded outline-2 outline-transparent -outline-offset-2 transition-[outline-color,outline-offset] duration-150 ease-[cubic-bezier(0,0,0.2,1)] tabular-nums focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
        :aria-label="showDuration ? 'Show remaining time' : 'Show duration'"
        @click="toggle"
    >
        {{
            showDuration
                ? formatTime(rangeEnd, rangeEnd)
                : formatTime(currentTime - rangeEnd, rangeEnd)
        }}
    </button>
</template>
