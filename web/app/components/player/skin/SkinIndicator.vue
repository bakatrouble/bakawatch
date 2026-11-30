// On-screen feedback for playback, seek and volume/status changes. The feedback layer // flashes an
indicator object; the parent keys this component so each flash restarts.
<script setup lang="ts">
    import { Badge } from '@/components/ui/badge';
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
    <div
        class="pointer-events-none absolute inset-0 grid grid-cols-3 place-items-center"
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
                v-if="indicator?.kind === 'playback'"
                :key="indicator.key"
                class="col-start-2 row-start-1 grid place-content-center rounded-full bg-background/80 p-4 text-foreground shadow-md backdrop-blur-sm transition-[opacity,scale] duration-250 ease-out"
            >
                <skin-icon :name="indicator.icon" class="block size-6.75" />
            </span>
            <span
                v-else-if="indicator?.kind === 'seek'"
                :key="indicator.key"
                class="grid place-content-center gap-1 rounded-full bg-background/80 p-4 text-center text-foreground shadow-md backdrop-blur-sm transition-[opacity,scale] duration-250 ease-out"
            >
                <skin-icon name="chevron" class="block size-6.75" />
                <span class="text-[13px] tabular-nums">{{ indicator.value }}</span>
            </span>
            <badge
                v-else-if="indicator"
                :key="indicator.key"
                variant="secondary"
                class="absolute top-3 h-auto gap-2 rounded-full bg-background/80 px-2.5 py-1 text-sm font-medium text-foreground shadow-md backdrop-blur-sm transition-[opacity,scale] duration-250 ease-out"
            >
                <skin-icon :name="indicator.icon" class="block size-4.5" />
                <span v-if="indicator.value !== ''" class="tabular-nums">
                    {{ indicator.value }}
                </span>
                <span v-else>{{ indicator.label }}</span>
            </badge>
        </transition>
    </div>
</template>
