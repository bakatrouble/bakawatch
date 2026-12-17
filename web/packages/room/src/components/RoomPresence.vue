// Viewers at the bottom of the room sidebar: the total count, then one row per viewer. // A viewer
the clicker may moderate opens a menu (owner only: role and kick); everyone else's // row is
read-only. Data comes from the room feed's presenceUsers.
<script setup lang="ts">
import type { ParticipantRole } from '@bakawatch/api/http/rooms.ts';
import type { RoomRole } from '@bakawatch/api/realtime/wire-types.ts';
import LoadingRows from '@bakawatch/common/components/LoadingRows.vue';
import { serverNowEstimateMs } from '@bakawatch/player/server-clock.ts';
import {
    DropdownMenu,
    DropdownMenuCheckboxItem,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@bakawatch/ui/components/dropdown-menu/index.ts';
import { UserX, Users } from '@lucide/vue';
import { useIntervalFn } from '@vueuse/core';
import { ref } from 'vue';

import type { PresenceUser } from '../composables/useRoomFeed';
import { presenceActions, roleLabel } from './presence-view';
import RoomPresenceRow from './RoomPresenceRow.vue';

const ROLE_OPTIONS: ParticipantRole[] = ['owner', 'cohost', 'guest'];

const { viewerRole } = defineProps<{
    users: PresenceUser[];
    viewerRole: RoomRole | null;
    // The room's first snapshot has not arrived yet: show loading, not "0 viewers".
    loading?: boolean;
}>();
const emit = defineEmits<{
    setRole: [userId: string, role: ParticipantRole];
    kick: [userId: string];
}>();

// A viewer with no heartbeat yet, or whose last one is older than STALE_MS, is dimmed.
// Every viewer stays in the list; the server drops rows that never heartbeat.
const STALE_MS = 5000;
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
    const actions = presenceActions(user, viewerRole);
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
    <section class="room-presence" aria-label="Viewers" data-testid="room-viewers">
        <p
            v-if="!loading"
            class="room-presence-total"
            :aria-label="`${users.length} viewers`"
            data-testid="room-presence-total"
        >
            <users class="size-3.5" aria-hidden="true" />
            {{ users.length }}
        </p>
        <ul v-if="users.length > 0" class="room-presence-list">
            <li
                v-for="user in users"
                :key="user.userId"
                :class="isStale(user) ? 'opacity-50' : ''"
                data-testid="room-presence-row"
            >
                <dropdown-menu v-if="hasMenu(user)">
                    <dropdown-menu-trigger as-child>
                        <button
                            type="button"
                            class="room-presence-user cursor-pointer hover:bg-muted"
                            :aria-label="`Actions for ${user.name}`"
                            :data-testid="`room-presence-actions-${user.name}`"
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
                                :data-testid="`room-presence-role-${role}`"
                                @update:model-value="
                                    (checked: boolean) => onRoleChecked(user, role, checked)
                                "
                            >
                                {{ roleLabel(role) }}
                            </dropdown-menu-checkbox-item>
                        </template>
                        <dropdown-menu-separator
                            v-if="
                                presenceActions(user, viewerRole).changeRole &&
                                presenceActions(user, viewerRole).kick
                            "
                        />
                        <dropdown-menu-item
                            v-if="presenceActions(user, viewerRole).kick"
                            variant="destructive"
                            data-testid="room-presence-kick"
                            @select="emit('kick', user.userId)"
                        >
                            <user-x class="size-3.5" aria-hidden="true" />
                            Kick
                        </dropdown-menu-item>
                    </dropdown-menu-content>
                </dropdown-menu>
                <div v-else class="room-presence-user cursor-default">
                    <room-presence-row :user="user" />
                </div>
            </li>
        </ul>
        <loading-rows v-else-if="loading" label="Loading viewers" :rows="2" row-class="h-6" />
        <p v-else class="text-sm text-muted-foreground">No viewers yet.</p>
    </section>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.room-presence {
    @apply flex shrink-0 flex-col gap-2 rounded-xl border border-border frosted p-3;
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
