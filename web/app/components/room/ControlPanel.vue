<script setup lang="ts">
    import { computed } from 'vue';

    // Compact phone remote: play/pause, seek +/-10 s, and rate. Dumb panel:
    // the page owns the room state and sends the playback:* messages.
    const RATES = [0.5, 1, 1.25, 1.5, 2];
    const SEEK_STEP_SEC = 10;

    const props = defineProps<{
        paused: boolean;
        positionSec: number;
        playbackRate: number;
        canMutate: boolean;
    }>();

    const emit = defineEmits<{
        (e: 'play'): void;
        (e: 'pause'): void;
        (e: 'seek-by', deltaSec: number): void;
        (e: 'rate', value: number): void;
    }>();

    const toggleLabel = computed(() => (props.paused ? 'Play' : 'Pause'));

    function formatSec(total: number): string {
        const clamped = Math.max(0, Math.floor(total));
        const minutes = Math.floor(clamped / 60);
        const seconds = clamped % 60;
        return `${minutes}:${seconds.toString().padStart(2, '0')}`;
    }

    function onToggle(): void {
        if (!props.canMutate) {
            return;
        }
        if (props.paused) {
            emit('play');
        } else {
            emit('pause');
        }
    }

    function onSeek(deltaSec: number): void {
        if (!props.canMutate) {
            return;
        }
        emit('seek-by', deltaSec);
    }

    function onRate(value: number): void {
        if (!props.canMutate || value === props.playbackRate) {
            return;
        }
        emit('rate', value);
    }
</script>

<template>
    <section
        class="control-panel"
        aria-label="playback controls"
        data-testid="control-playback-panel"
    >
        <p class="text-sm text-gray-300" aria-live="polite">
            {{ formatSec(props.positionSec) }} ·{{ props.playbackRate }}× ·
            {{ props.paused ? 'paused' : 'playing' }}
        </p>
        <div class="row-3">
            <button
                class="control-panel-seek"
                type="button"
                aria-label="back 10 seconds"
                data-testid="control-seek-back"
                :disabled="!props.canMutate"
                @click="onSeek(-SEEK_STEP_SEC)"
            >
                −10s
            </button>
            <button
                class="control-panel-toggle"
                type="button"
                :aria-label="toggleLabel"
                data-testid="control-play-toggle"
                :disabled="!props.canMutate"
                @click="onToggle"
            >
                {{ toggleLabel }}
            </button>
            <button
                class="control-panel-seek"
                type="button"
                aria-label="forward 10 seconds"
                data-testid="control-seek-forward"
                :disabled="!props.canMutate"
                @click="onSeek(SEEK_STEP_SEC)"
            >
                +10s
            </button>
        </div>
        <fieldset class="control-panel-rates">
            <legend class="sr-only">Playback rate</legend>
            <button
                v-for="value in RATES"
                :key="value"
                class="control-panel-rate"
                :class="value === props.playbackRate ? 'bg-blue-700 font-semibold' : 'bg-gray-700'"
                type="button"
                :aria-label="`rate ${value}`"
                :data-testid="`control-rate-${value}`"
                :aria-pressed="value === props.playbackRate"
                :disabled="!props.canMutate"
                @click="onRate(value)"
            >
                {{ value }}×
            </button>
        </fieldset>
        <p v-if="!props.canMutate" class="text-xs text-gray-500">
            View-only: owner or co-host role required to control playback.
        </p>
    </section>
</template>

<style scoped>
    @reference "../../style.css";

    .control-panel {
        @apply mx-auto flex w-full max-w-sm flex-col items-center gap-4 rounded border border-gray-700 bg-gray-900 p-4;
    }

    .control-panel-seek {
        @apply rounded bg-gray-700 px-4 py-2 text-lg font-semibold disabled:opacity-40;
    }

    .control-panel-toggle {
        @apply rounded bg-blue-700 px-6 py-2 text-lg font-semibold disabled:opacity-40;
    }

    .control-panel-rates {
        @apply flex flex-wrap items-center justify-center gap-2;
    }

    .control-panel-rate {
        @apply rounded px-3 py-1 text-sm disabled:opacity-40;
    }
</style>
