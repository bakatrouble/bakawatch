// Users strip for the room page: avatar cards with display name, // position/state line, and a role
badge. Read-only; data comes from the // room feed's presenceUsers (snapshot participants + presence
batch).
<script setup lang="ts">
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
            return 'Loading';
        }
        return user.paused ? 'Paused' : 'Playing';
    }

    function roleLabel(role: string): string {
        return role.length > 0 ? role.charAt(0).toUpperCase() + role.slice(1) : role;
    }

    function initial(name: string): string {
        const first = name.trim().charAt(0);
        return first === '' ? '?' : first.toUpperCase();
    }
</script>

<template>
    <section class="room-presence" aria-label="presence">
        <ul
            v-if="props.users.length > 0"
            class="grid grid-cols-[repeat(auto-fit,minmax(13rem,1fr))] gap-2"
        >
            <li v-for="user in props.users" :key="user.userId" class="room-presence-user">
                <span class="room-presence-avatar" aria-hidden="true">
                    {{ initial(user.name) }}
                </span>
                <span class="min-w-0 flex-1">
                    <span class="row-2">
                        <span
                            class="truncate text-sm font-medium text-card-foreground"
                            :title="user.name"
                        >
                            {{ user.name }}
                        </span>
                        <span v-if="user.isSelf" class="room-presence-self-badge"> You </span>
                    </span>
                    <span
                        class="block text-xs text-muted-foreground"
                        :class="user.error ? 'text-destructive' : ''"
                        :title="user.error ?? undefined"
                    >
                        {{ formatMs(user.positionMs) }}
                        · {{ stateLabel(user) }}
                    </span>
                </span>
                <span v-if="user.role" class="room-presence-role-badge">
                    {{ roleLabel(user.role) }}
                </span>
            </li>
        </ul>
        <p v-else class="text-sm text-muted-foreground">No presence yet.</p>
    </section>
</template>

<style scoped>
    @reference "../../style.css";

    .room-presence {
        @apply rounded-xl border border-border bg-card p-3;
    }

    .room-presence-user {
        @apply flex items-center gap-3 rounded-lg border border-border bg-muted/40 px-3 py-2;
    }

    .room-presence-avatar {
        @apply flex size-9 shrink-0 items-center justify-center rounded-full bg-secondary text-sm font-semibold text-secondary-foreground;
    }

    .room-presence-self-badge {
        @apply shrink-0 rounded bg-secondary px-1.5 py-0.5 text-[11px] text-secondary-foreground;
    }

    .room-presence-role-badge {
        @apply shrink-0 rounded-full bg-primary px-2 py-0.5 text-[11px] font-medium text-primary-foreground;
    }
</style>
