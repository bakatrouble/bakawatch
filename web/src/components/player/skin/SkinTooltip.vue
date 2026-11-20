// Hover tooltip: pill label with an optional shortcut kbd hint. Opens after the packaged 600 ms //
delay on hover or keyboard focus of the wrapping control, and is kept inside the player.
<script setup lang="ts">
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import { fitInsidePlayer } from './fitInsidePlayer';

    withDefaults(
        defineProps<{
            label: string;
            shortcut?: string;
        }>(),
        { shortcut: '' },
    );

    const rootRef = ref<HTMLSpanElement | null>(null);
    let anchor: HTMLElement | null = null;

    function fit(): void {
        if (rootRef.value) {
            fitInsidePlayer(rootRef.value, true);
        }
    }

    onMounted(() => {
        anchor = rootRef.value?.parentElement ?? null;
        anchor?.addEventListener('pointerenter', fit);
        anchor?.addEventListener('focusin', fit);
    });

    onBeforeUnmount(() => {
        anchor?.removeEventListener('pointerenter', fit);
        anchor?.removeEventListener('focusin', fit);
    });
</script>

<template>
    <span
        ref="rootRef"
        class="media-tooltip pointer-events-none absolute bottom-[calc(100%+12px)] left-1/2 z-50 scale-95 whitespace-nowrap rounded-[99px] bg-[#ffffff1a] px-2.5 py-1 text-[13px] text-white opacity-0 shadow-[0_0_0_1px_#0000001a,0_1px_3px_0_#00000026,0_1px_2px_-1px_#00000026] backdrop-blur-[16px] backdrop-saturate-[125%] transition-[opacity,scale,filter] duration-100 ease-[cubic-bezier(0,0,0.2,1)] delay-0 blur-[4px] group-hover:scale-100 group-hover:opacity-100 group-hover:blur-none group-hover:delay-[600ms] group-focus-visible:scale-100 group-focus-visible:opacity-100 group-focus-visible:blur-none group-focus-visible:delay-[600ms]"
        role="tooltip"
    >
        <span class="media-tooltip-label">{{ label }}</span>
        <span
            v-if="shortcut !== ''"
            class="media-tooltip-shortcut ml-1 inline-block min-w-[1.5em] rounded-[4px] bg-[#ffffff26] p-[0.1em] text-center text-[11px] font-semibold leading-[1.25]"
            >{{
                shortcut
            }}</span
        >
    </span>
</template>
