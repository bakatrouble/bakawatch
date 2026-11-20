// Viewers at the bottom of the room sidebar: the total count, then one row per viewer with the //
name, an accent dot for "You", a status pill (icon plus position) and a coloured line on the right
// edge for the role. Read-only; data comes from the room feed's presenceUsers.
<script setup lang="ts">
    import { CircleAlertIcon, LoaderCircleIcon, PauseIcon, PlayIcon, UsersIcon } from '@lucide/vue';
    import UTooltip from '@nuxt/ui/components/Tooltip.vue';
    import type { PresenceUser } from '../../composables/useRoomFeed';

    const props = defineProps<{ users: PresenceUser[] }>();

    // A missing position renders as "--:--", never "NaN:NaN".
    function formatMs(ms: number): string {
        if (typeof ms !== 'number' || !Number.isFinite(ms) || ms < 0) {
            return '--:--';
        }
        const total = Math.floor(ms / 1000);
        const minutes = Math.floor(total / 60);
        const seconds = total % 60;
        return `${minutes}:${seconds.toString().padStart(2, '0')}`;
    }

    function stateLabel(user: PresenceUser): string {
        if (user.error) {
            return 'Error';
        }
        if (user.loading) {
            return 'Buffering';
        }
        return user.paused ? 'Paused' : 'Playing';
    }

    // Full name, role and state; an error adds its text.
    function tooltipText(user: PresenceUser): string {
        const parts = [user.name, roleLabel(user.role), stateLabel(user)];
        if (user.error) {
            parts.push(user.error);
        }
        return parts.join(' · ');
    }

    function statusIcon(user: PresenceUser) {
        if (user.error) {
            return CircleAlertIcon;
        }
        if (user.loading) {
            return LoaderCircleIcon;
        }
        return user.paused ? PauseIcon : PlayIcon;
    }

    function roleLabel(role: string | null): string {
        if (!role) {
            return 'Viewer';
        }
        return role.charAt(0).toUpperCase() + role.slice(1);
    }

    // Owner red, moderator orange (the app's primary), everyone else neutral.
    function roleClass(role: string | null): string {
        if (role === 'owner') {
            return 'bg-destructive';
        }
        if (role === 'moderator') {
            return 'bg-primary';
        }
        return 'bg-muted-foreground';
    }
</script>

<template>
    <section class="room-presence" aria-label="Viewers">
        <p class="room-presence-total" :aria-label="`${props.users.length} viewers`">
            <users-icon class="size-3.5" aria-hidden="true" />
            {{ props.users.length }}
        </p>
        <ul v-if="props.users.length > 0" class="room-presence-list">
            <u-tooltip
                v-for="user in props.users"
                :key="user.userId"
                :text="tooltipText(user)"
                :delay-duration="0"
                :content="{ side: 'top' }"
                :ui="{
                    content: 'light pointer-events-none bg-white text-black',
                    arrow: 'fill-white',
                }"
            >
                <li class="room-presence-user">
                    <span class="room-presence-name">{{ user.name }}</span>
                    <span
                        v-if="user.isSelf"
                        class="room-presence-self"
                        role="img"
                        aria-label="You"
                    />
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
                    <span
                        class="room-presence-role"
                        :class="roleClass(user.role)"
                        role="img"
                        :aria-label="roleLabel(user.role)"
                    />
                </li>
            </u-tooltip>
        </ul>
        <p v-else class="text-sm text-muted-foreground">No viewers yet.</p>
    </section>
</template>

<style scoped>
    @reference "../../style.css";

    .room-presence {
        @apply flex shrink-0 flex-col gap-2 rounded-xl border border-border bg-card p-3;
    }

    .room-presence-total {
        @apply m-0 flex items-center justify-center gap-1.5 text-sm font-medium text-muted-foreground;
    }

    .room-presence-list {
        @apply m-0 flex max-h-40 flex-col gap-1.5 overflow-y-auto p-0 list-none;
    }

    .room-presence-user {
        @apply relative flex cursor-pointer items-center gap-2 rounded-lg bg-muted/40 py-2 pr-4 pl-3 text-sm;
    }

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
        @apply absolute inset-y-1.5 right-1 w-1 rounded-full;
    }
</style>
