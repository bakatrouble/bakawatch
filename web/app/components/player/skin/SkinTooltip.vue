// Hover tooltip: label with an optional shortcut hint. Opens after the packaged 600 ms delay on //
hover or keyboard focus of the wrapping control, and is kept inside the player. This is styled //
with the shadcn tooltip tokens but is not the shadcn TooltipContent: that portals to document.body,
// which leaves the player (and so is hidden) while the player is fullscreen.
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
    <span
        ref="rootRef"
        role="tooltip"
        class="pointer-events-none absolute bottom-[calc(100%+12px)] left-1/2 flex scale-95 items-center gap-1.5 rounded-md frosted px-3 py-1.5 text-xs whitespace-nowrap text-foreground opacity-0 blur-xs transition-[opacity,scale,filter] delay-0 duration-100 ease-out group-hover:scale-100 group-hover:opacity-100 group-hover:blur-none group-hover:delay-[600ms] group-focus-visible:scale-100 group-focus-visible:opacity-100 group-focus-visible:blur-none group-focus-visible:delay-[600ms]"
    >
        <span>{{ label }}</span>
        <kbd
            v-if="shortcut !== ''"
            class="inline-flex min-w-[1.5em] items-center justify-center rounded bg-background/20 px-1 text-[11px] leading-tight font-semibold"
        >
            {{ shortcut }}
        </kbd>
    </span>
</template>
