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

    defineProps<{ indicator: SkinIndicatorState }>();
</script>

<template>
    <div
        class="video-status-indicators pointer-events-none absolute inset-0 z-20 grid grid-cols-[repeat(3,minmax(0,1fr))] place-items-center"
        aria-hidden="true"
    >
        <!-- The fade sits on the shapes, not on this wrapper: an ancestor with opacity < 1 would
    stop the shapes' backdrop blur during the transition. -->
        <transition
            appear
            enter-from-class="opacity-0 scale-90"
            leave-to-class="opacity-0 scale-90"
        >
            <span
                v-if="indicator.kind === 'playback'"
                class="media-playback-status-indicator col-start-2 row-start-1 grid place-content-center rounded-full bg-[rgb(0,0,0,0.35)] p-4 text-white backdrop-blur-[8px] transition-[opacity,scale] duration-[250ms] ease-[cubic-bezier(0,0,0.2,1)]"
            >
                <skin-icon :name="indicator.icon" class="block h-[27px] w-[27px]" />
            </span>
            <span
                v-else-if="indicator.kind === 'seek'"
                class="media-seek-indicator grid place-content-center gap-1 p-4 text-center text-white transition-[opacity,scale] duration-[250ms] ease-[cubic-bezier(0,0,0.2,1)]"
            >
                <skin-icon name="chevron" class="block h-[27px] w-[27px]" />
                <span class="text-[13px] tabular-nums">{{ indicator.value }}</span>
            </span>
            <span
                v-else
                class="media-indicator absolute top-3 flex items-center gap-2 rounded-[99px] bg-[rgb(0,0,0,0.25)] px-2.5 py-1 font-medium text-white shadow-[0_0_0_1px_#0000001a,0_1px_3px_0_#00000026,0_1px_2px_-1px_#00000026] backdrop-blur-[16px] backdrop-saturate-[125%] transition-[opacity,scale] duration-[250ms] ease-[cubic-bezier(0,0,0.2,1)]"
            >
                <skin-icon :name="indicator.icon" class="block h-[18px] w-[18px]" />
                <span v-if="indicator.value !== ''" class="text-[13px] tabular-nums">{{
                    indicator.value
                }}</span>
                <span v-else class="text-[13px]">{{ indicator.label }}</span>
            </span>
        </transition>
    </div>
</template>
