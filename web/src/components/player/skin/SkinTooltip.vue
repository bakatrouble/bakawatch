// Hover tooltip: pill label with an optional shortcut kbd hint. Opens after the packaged 600 ms //
delay on hover or keyboard focus of the wrapping control, and is kept inside the player.
<script setup lang="ts">
    import { useEventListener } from '@vueuse/core';
    import { ref } from 'vue';
    import { fitInsidePlayer } from './fitInsidePlayer';

    withDefaults(
        defineProps<{
            label: string;
            shortcut?: string;
        }>(),
        { shortcut: '' },
    );

    const rootRef = ref<HTMLSpanElement | null>(null);

    function fit(): void {
        if (rootRef.value) {
            fitInsidePlayer(rootRef.value, true);
        }
    }

    // The anchor is the wrapping control (this tooltip's parent); listeners
    // attach once it exists and are removed on unmount.
    useEventListener(() => rootRef.value?.parentElement ?? null, ['pointerenter', 'focusin'], fit);
</script>

<template>
    <span ref="rootRef" class="skin-tooltip-bubble skin-surface" role="tooltip">
        <span>{{ label }}</span>
        <span v-if="shortcut !== ''" class="skin-tooltip-kbd">{{ shortcut }}</span>
    </span>
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-tooltip-bubble {
        @apply pointer-events-none absolute bottom-[calc(100%+12px)] left-1/2 z-50 scale-95 rounded-full bg-skin-surface px-2.5 py-1 text-[13px] whitespace-nowrap text-white opacity-0 blur-xs transition-[opacity,scale,filter] delay-0 duration-100 ease-out group-hover:scale-100 group-hover:opacity-100 group-hover:blur-none group-hover:delay-[600ms] group-focus-visible:scale-100 group-focus-visible:opacity-100 group-focus-visible:blur-none group-focus-visible:delay-[600ms];
    }

    .skin-tooltip-kbd {
        @apply ml-1 inline-block min-w-[1.5em] rounded-[4px] bg-skin-kbd p-[0.1em] text-center text-[11px] leading-tight font-semibold;
    }
</style>
