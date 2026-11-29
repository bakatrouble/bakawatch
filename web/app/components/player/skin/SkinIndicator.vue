// On-screen feedback for playback, seek and volume/status changes. The feedback layer // flashes an
indicator object; the parent keys this component so each flash restarts.
<script setup lang="ts">
    import SkinIcon from './SkinIcon';

    export interface SkinIndicatorState {
        kind: 'volume' | 'status' | 'seek' | 'playback';
        icon: string;
        label: string;
        value: string;
        key: number;
    }

    // Null once the notification has timed out: the leave transition below still plays.
    defineProps<{ indicator: SkinIndicatorState | null }>();
</script>

<template>
    <div class="skin-indicator-layer" aria-hidden="true">
        <!-- The fade sits on the shapes, not on this wrapper: an ancestor with opacity < 1 would
    stop the shapes' backdrop blur during the transition. -->
        <transition
            appear
            enter-from-class="opacity-0 scale-90"
            leave-to-class="opacity-0 scale-90"
        >
            <span
                v-if="indicator?.kind === 'playback'"
                :key="indicator.key"
                class="skin-indicator-playback"
            >
                <skin-icon :name="indicator.icon" class="block size-6.75" />
            </span>
            <span
                v-else-if="indicator?.kind === 'seek'"
                :key="indicator.key"
                class="skin-indicator-seek"
            >
                <skin-icon name="chevron" class="block size-6.75" />
                <span class="text-[13px] tabular-nums">{{ indicator.value }}</span>
            </span>
            <span
                v-else-if="indicator"
                :key="indicator.key"
                class="skin-indicator-status skin-surface"
            >
                <skin-icon :name="indicator.icon" class="block size-4.5" />
                <span v-if="indicator.value !== ''" class="text-[13px] tabular-nums">{{
                    indicator.value
                }}</span>
                <span v-else class="text-[13px]">{{ indicator.label }}</span>
            </span>
        </transition>
    </div>
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-indicator-layer {
        @apply pointer-events-none absolute inset-0 grid grid-cols-3 place-items-center;
    }

    .skin-indicator-playback {
        @apply col-start-2 row-start-1 grid place-content-center rounded-full bg-skin-scrim p-4 text-white backdrop-blur-sm transition-[opacity,scale] duration-250 ease-out;
    }

    .skin-indicator-seek {
        @apply grid place-content-center gap-1 p-4 text-center text-white transition-[opacity,scale] duration-250 ease-out;
    }

    .skin-indicator-status {
        @apply absolute top-3 flex items-center gap-2 rounded-full bg-skin-scrim-soft px-2.5 py-1 font-medium text-white transition-[opacity,scale] duration-250 ease-out;
    }
</style>
