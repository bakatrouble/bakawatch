<script setup lang="ts">
    // One viewer's row content: role colour line, name, the "You" dot, and the
    // status pill (icon plus position), with the full name and state on hover.
    // Rendered inside the list entry, which is a button when the viewer has
    // actions and a plain box otherwise.
    import { CircleAlertIcon, LoaderCircleIcon, PauseIcon, PlayIcon } from '@lucide/vue';
    import UTooltip from '@nuxt/ui/components/Tooltip.vue';
    import type { PresenceUser } from '../../composables/useRoomFeed';
    import { formatMs } from '../../stores/room-presence';
    import { roleClass, roleLabel, stateLabel, tooltipText } from './presence-view';

    defineProps<{ user: PresenceUser }>();

    function statusIcon(user: PresenceUser) {
        if (user.error) {
            return CircleAlertIcon;
        }
        if (user.loading) {
            return LoaderCircleIcon;
        }
        return user.paused ? PauseIcon : PlayIcon;
    }
</script>

<template>
    <u-tooltip
        :text="tooltipText(user)"
        :delay-duration="0"
        :content="{ side: 'top' }"
        :ui="{
            content: 'light tooltip-passthrough bg-white text-black',
            arrow: 'fill-white',
        }"
    >
        <span class="flex min-w-0 flex-1 items-center gap-2">
            <span
                class="room-presence-role"
                :class="roleClass(user.role)"
                role="img"
                :aria-label="roleLabel(user.role)"
            />
            <span class="room-presence-name">{{ user.name }}</span>
            <span v-if="user.isSelf" class="room-presence-self" role="img" aria-label="You" />
            <span
                class="room-presence-status"
                :class="user.error ? 'text-destructive' : ''"
                :aria-label="stateLabel(user)"
            >
                <component
                    :is="statusIcon(user)"
                    class="size-3"
                    :class="user.loading ? 'animate-spin' : ''"
                    aria-hidden="true"
                />
                {{ formatMs(user.positionMs) }}
            </span>
        </span>
    </u-tooltip>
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
