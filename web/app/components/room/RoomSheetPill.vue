<script setup lang="ts">
    // Footer pill that opens the closed bottom sheet: a grip and the open tab's name
    // with its item count. It fades and slides in and out with the sheet; the page
    // wires the pointer and click handlers, which fall through to the wrapper.
    import { computed } from 'vue';
    import type { SidebarTab } from './sidebar-tab';

    const props = defineProps<{
        show: boolean;
        tab: SidebarTab;
        count: number;
    }>();

    const label = computed(() => {
        if (props.tab === 'playlist') {
            return `Playlist · ${props.count}`;
        }
        return props.tab === 'logs' ? 'Logs' : 'Watchers';
    });
</script>

<template>
    <div class="room-sheet-pill-wrap">
        <transition name="room-sheet-pill" appear>
            <button
                v-if="props.show"
                type="button"
                class="room-sheet-pill"
                data-testid="room-sheet-pill"
            >
                <span class="room-sheet-pill-grip" aria-hidden="true" />
                <span>{{ label }}</span>
            </button>
        </transition>
    </div>
</template>

<style scoped>
    @reference "../../style.css";

    .room-sheet-pill-wrap {
        @apply flex justify-center;
    }

    .room-sheet-pill {
        @apply flex h-9 touch-none flex-col items-center gap-1 rounded-full border border-border frosted px-4 pt-1.5 pb-1 text-xs font-medium text-foreground shadow-md;
        transition:
            opacity 200ms ease-out,
            transform 200ms ease-out;
    }

    .room-sheet-pill-grip {
        @apply block h-1 w-8 rounded-full bg-muted-foreground/50;
    }

    .room-sheet-pill-enter-from,
    .room-sheet-pill-leave-to {
        opacity: 0;
        transform: translateY(100%);
    }

    @media (prefers-reduced-motion: reduce) {
        .room-sheet-pill {
            transition: none;
        }
    }
</style>
