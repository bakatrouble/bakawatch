<script setup lang="ts">
    // One viewer's row content: role colour line, name, the "You" dot, and the
    // status pill (icon plus position). Hovering anywhere on the row shows the role
    // name in a tooltip above the role pill. Rendered inside the list entry, which
    // is a button when the viewer has actions and a plain box otherwise.
    import { CircleAlert, LoaderCircle, Pause, Play } from '@lucide/vue';
    import type { Component } from 'vue';
    import { ref } from 'vue';
    import {
        Tooltip,
        TooltipContent,
        TooltipProvider,
        TooltipTrigger,
    } from '@/components/ui/tooltip';
    import type { PresenceUser } from '../../composables/useRoomFeed';
    import { formatMs } from '../../stores/room-presence';
    import { roleClass, roleLabel, stateLabel } from './presence-view';

    defineProps<{ user: PresenceUser }>();

    // The row, not the pill, is what the pointer must reach to open the tooltip.
    const rowHovered = ref(false);

    function statusIcon(user: PresenceUser): Component {
        if (user.error) {
            return CircleAlert;
        }
        if (user.loading) {
            return LoaderCircle;
        }
        return user.paused ? Pause : Play;
    }

    // Play and pause are filled; the loader and the error icon keep their outline.
    function statusFill(user: PresenceUser): string {
        return user.error || user.loading ? 'none' : 'currentColor';
    }
</script>

<template>
    <span
        class="flex min-w-0 flex-1 items-center gap-2"
        @pointerenter="rowHovered = true"
        @pointerleave="rowHovered = false"
    >
        <tooltip-provider>
            <tooltip :open="rowHovered" :delay-duration="0">
                <tooltip-trigger as-child>
                    <span
                        class="room-presence-role"
                        :class="roleClass(user.role)"
                        role="img"
                        :aria-label="roleLabel(user.role)"
                    />
                </tooltip-trigger>
                <tooltip-content side="top" class="tooltip-passthrough">
                    {{ roleLabel(user.role) }}
                </tooltip-content>
            </tooltip>
        </tooltip-provider>
        <span class="room-presence-name" data-testid="room-presence-name">
            {{ user.name }}
        </span>
        <span
            v-if="user.isSelf"
            class="room-presence-self"
            role="img"
            aria-label="You"
            data-testid="room-presence-self"
        />
        <span
            class="room-presence-status"
            :class="user.error ? 'text-destructive' : ''"
            :aria-label="stateLabel(user)"
        >
            <component
                :is="statusIcon(user)"
                class="size-4"
                :class="user.loading ? 'animate-spin' : ''"
                :fill="statusFill(user)"
                aria-hidden="true"
            />
            {{ formatMs(user.positionMs) }}
        </span>
    </span>
</template>

<style scoped>
    @reference "../../style.css";

    .room-presence-name {
        @apply min-w-0 flex-1 truncate font-medium text-card-foreground;
    }

    .room-presence-self {
        @apply size-1.5 shrink-0 rounded-full bg-primary;
    }

    .room-presence-status {
        @apply flex shrink-0 items-center gap-1 rounded-full bg-muted px-2 py-0.5 text-xs text-muted-foreground tabular-nums;
    }

    .room-presence-role {
        @apply my-0.5 w-1 shrink-0 self-stretch rounded-full;
    }
</style>
