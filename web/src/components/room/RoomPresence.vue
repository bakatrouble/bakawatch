// Viewers at the bottom of the room sidebar: the total count, then one row per viewer. // A viewer
the clicker may moderate opens a menu (owner only: role and kick); everyone else's row is read-only.
Data comes from the room feed's presenceUsers.
<script setup lang="ts">
    import { UsersIcon } from '@lucide/vue';
    import { useIntervalFn } from '@vueuse/core';
    import { computed, ref } from 'vue';
    import {
        DropdownMenu,
        DropdownMenuCheckboxItem,
        DropdownMenuContent,
        DropdownMenuItem,
        DropdownMenuTrigger,
    } from '@/components/ui/dropdown-menu';
    import type { ParticipantRole } from '../../api/http/rooms';
    import type { PresenceUser } from '../../composables/useRoomFeed';
    import { serverNowEstimateMs } from '../../player/server-clock';
    import type { RoomRole } from '../../realtime/wire-types';
    import { presenceActions, roleLabel } from './presence-view';
    import RoomPresenceRow from './RoomPresenceRow.vue';

    const ROLE_OPTIONS: ParticipantRole[] = ['owner', 'cohost', 'guest'];

    const props = defineProps<{ users: PresenceUser[]; viewerRole: RoomRole | null }>();
    const emit = defineEmits<{
        setRole: [userId: string, role: ParticipantRole];
        kick: [userId: string];
    }>();

    // A viewer with no heartbeat yet, or whose last one is older than STALE_MS, is dimmed.
    // Every viewer stays in the list; the server drops rows that never heartbeat.
    const STALE_MS = 5_000;
    const nowMs = ref(Date.now());
    useIntervalFn(() => {
        nowMs.value = Date.now();
    }, 1000);

    // Age of a viewer's last update on the server clock, in ms; null when not known.
    function ageMs(user: PresenceUser): number | null {
        if (user.updatedAt === null) {
            return null;
        }
        return serverNowEstimateMs(nowMs.value) - user.updatedAt;
    }

    // Dimmed when there is no heartbeat yet, or the last one is too old.
    function isStale(user: PresenceUser): boolean {
        const age = ageMs(user);
        return age === null || age > STALE_MS;
    }

    // Whether the clicker may take any action on this entry: the menu is shown only then.
    function hasMenu(user: PresenceUser): boolean {
        const actions = presenceActions(user, props.viewerRole);
        return actions.changeRole || actions.kick;
    }

    // One role at a time: picking an option sets it; the current one is ignored.
    function onRoleChecked(user: PresenceUser, role: ParticipantRole, checked: boolean): void {
        if (checked && user.role !== role) {
            emit('setRole', user.userId, role);
        }
    }
</script>

<template>
    <section class="room-presence" aria-label="Viewers">
        <p class="room-presence-total" :aria-label="`${users.length} viewers`">
            <users-icon class="size-3.5" aria-hidden="true" />
            {{ users.length }}
        </p>
        <ul v-if="users.length > 0" class="room-presence-list">
            <li v-for="user in users" :key="user.userId" :class="isStale(user) ? 'opacity-50' : ''">
                <dropdown-menu v-if="hasMenu(user)">
                    <dropdown-menu-trigger as-child>
                        <button
                            type="button"
                            class="room-presence-user cursor-pointer hover:bg-muted"
                            :aria-label="`Actions for ${user.name}`"
                        >
                            <room-presence-row :user="user" />
                        </button>
                    </dropdown-menu-trigger>
                    <dropdown-menu-content align="start" side="top">
                        <template v-if="presenceActions(user, viewerRole).changeRole">
                            <dropdown-menu-checkbox-item
                                v-for="role in ROLE_OPTIONS"
                                :key="role"
                                :model-value="user.role === role"
                                @update:model-value="
                                    (checked: boolean) => onRoleChecked(user, role, checked)
                                "
                            >
                                {{ roleLabel(role) }}
                            </dropdown-menu-checkbox-item>
                        </template>
                        <dropdown-menu-item
                            v-if="presenceActions(user, viewerRole).kick"
                            variant="destructive"
                            @select="emit('kick', user.userId)"
                        >
                            Kick
                        </dropdown-menu-item>
                    </dropdown-menu-content>
                </dropdown-menu>
                <div v-else class="room-presence-user">
                    <room-presence-row :user="user" />
                </div>
            </li>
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
        @apply flex w-full items-center gap-2 rounded-lg bg-muted/60 py-2 px-3 text-left text-sm;
    }
</style>
