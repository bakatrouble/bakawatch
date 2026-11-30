// Room settings form in three tabs: General (display name, slug), Security (join password, //
default join role, admission info) and Playback (YouTube player, SponsorBlock). The tabs // keep
every panel mounted, so drafts survive a tab switch and switching needs no request. All // sends go
through the useRoomSecurity controller prop, like PlaylistPanel does.
<script setup lang="ts">
import { useErrorToast } from '@bakawatch/core/composables/useErrorToast.ts';
import InstantText from '@bakawatch/shared/components/InstantText.vue';
import { UiBadge } from '@bakawatch/ui/components/badge/index.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { InputGroup, InputGroupButton } from '@bakawatch/ui/components/input/index.ts';
import {
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
    UiSelect,
} from '@bakawatch/ui/components/select/index.ts';
import { UiTabs, TabsContent, TabsList, TabsTrigger } from '@bakawatch/ui/components/tabs/index.ts';
import { Check, KeyRound, Trash2, X } from '@lucide/vue';
import { computed, ref, watch } from 'vue';

import type {
    DefaultJoinRole,
    RoomSecurityController,
    YoutubeIframeOverride,
} from '../composables/useRoomSecurity';
import RoomSponsorBlockSettings from './RoomSponsorBlockSettings.vue';
import SettingsSeparator from './SettingsSeparator.vue';

const {
    canDelete: canDeleteProp = false,
    controller,
    isOwner: isOwnerProp = true,
    isSiteAdmin = false,
    signedIn = false,
} = defineProps<{
    controller: RoomSecurityController;
    isOwner?: boolean;
    // A site admin may change the YouTube mode without owning the room.
    isSiteAdmin?: boolean;
    signedIn?: boolean;
    canDelete?: boolean;
}>();

const emit = defineEmits<{ 'delete-click': [] }>();

function onDelete(): void {
    emit('delete-click');
}

const security = computed(() => controller.security.value);
const settingsError = computed(() => controller.settingsError.value);
useErrorToast(() => settingsError.value, 'Room settings');
const settingsPending = computed(() => controller.settingsPending.value);
const password = ref('');
const roleDraft = ref<DefaultJoinRole>(security.value.defaultJoinRole);
const youtubeDraft = ref<'on' | 'off' | 'default'>(
    toYoutubeDraft(controller.youtubeIframeOverride.value),
);
// Pre-filled with the current name; blank clears to the slug.
const nameDraft = ref(controller.displayName.value ?? '');
// Pre-filled with the current slug; saving moves the room and
// makes it permanent. Only the signed-in owner sees this field.
const slugDraft = ref(controller.slug.value ?? '');

watch(
    () => controller.displayName.value,
    (name) => {
        nameDraft.value = name ?? '';
    },
);

watch(
    () => controller.slug.value,
    (slug) => {
        slugDraft.value = slug ?? '';
    },
);

watch(
    () => security.value.defaultJoinRole,
    (role) => {
        roleDraft.value = role;
    },
);

watch(
    () => controller.youtubeIframeOverride.value,
    (override) => {
        youtubeDraft.value = toYoutubeDraft(override);
    },
);

function toYoutubeDraft(override: YoutubeIframeOverride): 'on' | 'off' | 'default' {
    if (override === true) {
        return 'on';
    }
    if (override === false) {
        return 'off';
    }
    return 'default';
}

const roleItems = [
    { label: 'Guest', value: 'guest' },
    { label: 'Co-host', value: 'cohost' },
];

const youtubeItems = [
    { label: 'IFrame player', value: 'on' },
    { label: 'Proxy / HLS', value: 'off' },
    { label: 'Server default', value: 'default' },
];

async function onSetPassword(): Promise<void> {
    if (await controller.setPassword(password.value)) {
        password.value = '';
    }
}

async function onSaveName(): Promise<void> {
    await controller.setDisplayName(nameDraft.value);
}

async function onSaveSlug(): Promise<void> {
    await controller.setSlug(slugDraft.value);
}

async function onClearPassword(): Promise<void> {
    await controller.clearPassword();
}

async function onRoleSelect(value: unknown): Promise<void> {
    if (value === 'guest' || value === 'cohost') {
        roleDraft.value = value;
        await controller.setDefaultRole(value);
    }
}

function youtubeOverride(value: 'on' | 'off' | 'default'): boolean | null {
    if (value === 'on') {
        return true;
    }
    if (value === 'off') {
        return false;
    }
    return null;
}

async function onYoutubeSelect(value: unknown): Promise<void> {
    if (value === 'on' || value === 'off' || value === 'default') {
        youtubeDraft.value = value;
        await controller.setYoutubeIframe(youtubeOverride(value));
    }
}
</script>

<template>
    <section class="flex min-h-0 flex-1 flex-col gap-2" aria-label="room settings">
        <!-- Only the owner has a General and a Security tab; everyone who opens the
             panel has Playback (the owner or a site admin changes the YouTube mode).
             Panels stay mounted (force-mount), so drafts survive a tab switch. -->
        <ui-tabs
            :default-value="isOwnerProp ? 'general' : 'playback'"
            class="flex min-h-0 w-full flex-1 flex-col gap-0"
        >
            <tabs-list class="mb-2 shrink-0">
                <tabs-trigger
                    v-if="isOwner"
                    value="general"
                    data-testid="room-settings-tab-general"
                >
                    General
                </tabs-trigger>
                <tabs-trigger
                    v-if="isOwner"
                    value="security"
                    data-testid="room-settings-tab-security"
                >
                    Security
                </tabs-trigger>
                <tabs-trigger value="playback" data-testid="room-settings-tab-playback">
                    Playback
                </tabs-trigger>
            </tabs-list>
            <tabs-content
                v-if="isOwner"
                value="general"
                force-mount
                class="min-h-0 flex-1 overflow-y-auto"
            >
                <div class="flex flex-col gap-2 pt-2">
                    <template v-if="isOwner">
                        <h3 class="text-sm font-semibold text-foreground">Display name</h3>
                        <input-group class="bg-transparent">
                            <input
                                v-model="nameDraft"
                                type="text"
                                placeholder="Room display name"
                                aria-label="room display name"
                                maxlength="64"
                                :disabled="settingsPending"
                                class="min-w-0 flex-1"
                                data-testid="room-settings-display-name-input"
                            />
                            <input-group-button
                                type="button"
                                variant="default"
                                aria-label="Save name"
                                title="Save name"
                                :disabled="settingsPending"
                                data-testid="room-settings-save-name"
                                @click="onSaveName"
                            >
                                <check class="size-4" aria-hidden="true" />
                            </input-group-button>
                        </input-group>
                        <p class="text-xs text-muted-foreground">
                            Shown in the header and My rooms instead of the room id. Blank clears
                            back to the id. Only the owner can change it.
                        </p>
                    </template>
                    <settings-separator v-if="isOwner && signedIn" />
                    <div v-if="isOwner && signedIn" class="flex flex-col gap-2">
                        <h3 class="text-sm font-semibold text-foreground">Room slug</h3>
                        <input-group class="bg-transparent">
                            <input
                                v-model="slugDraft"
                                type="text"
                                placeholder="Room slug"
                                aria-label="room slug"
                                maxlength="128"
                                :disabled="settingsPending"
                                class="min-w-0 flex-1"
                                data-testid="room-settings-slug-input"
                            />
                            <input-group-button
                                type="button"
                                variant="default"
                                aria-label="Save slug"
                                title="Save slug"
                                :disabled="settingsPending"
                                data-testid="room-settings-save-slug"
                                @click="onSaveSlug"
                            >
                                <check class="size-4" aria-hidden="true" />
                            </input-group-button>
                        </input-group>
                        <p class="text-xs text-muted-foreground">
                            Moves the room to this address and makes it permanent. Letters, numbers,
                            dashes and underscores, up to 128 characters.
                        </p>
                    </div>
                </div>
            </tabs-content>
            <tabs-content
                v-if="isOwner"
                value="security"
                force-mount
                class="min-h-0 flex-1 overflow-y-auto"
            >
                <div class="flex flex-col gap-2 pt-2">
                    <div class="room-settings-head">
                        <h2 class="text-sm font-semibold">Room password</h2>
                        <ui-badge :variant="security.joinPasswordEnabled ? 'default' : 'secondary'">
                            {{ security.joinPasswordEnabled ? 'set' : 'not set' }}
                        </ui-badge>
                    </div>
                    <input-group v-if="isOwner" class="bg-transparent">
                        <input
                            v-model="password"
                            type="password"
                            placeholder="New join password"
                            aria-label="new join password"
                            :disabled="settingsPending"
                            class="min-w-0 flex-1"
                            data-testid="room-settings-join-password-input"
                        />
                        <input-group-button
                            type="button"
                            variant="default"
                            aria-label="Set password"
                            title="Set password"
                            :disabled="password === ''"
                            data-testid="room-settings-set-password"
                            @click="onSetPassword"
                        >
                            <key-round class="size-4" aria-hidden="true" />
                        </input-group-button>
                        <input-group-button
                            type="button"
                            variant="outline"
                            aria-label="Clear password"
                            title="Clear password"
                            :disabled="!security.joinPasswordEnabled"
                            data-testid="room-settings-clear-password"
                            @click="onClearPassword"
                        >
                            <x class="size-4" aria-hidden="true" />
                        </input-group-button>
                    </input-group>
                    <settings-separator v-if="isOwner" />
                    <div v-if="isOwner" class="row-2">
                        <span
                            class="text-sm font-semibold text-foreground"
                            id="default-join-role-label"
                        >
                            Default join role
                        </span>
                        <ui-select
                            :model-value="roleDraft"
                            :disabled="settingsPending"
                            @update:model-value="onRoleSelect"
                        >
                            <select-trigger
                                class="ml-auto w-36"
                                aria-labelledby="default-join-role-label"
                                data-testid="room-settings-join-role-select"
                            >
                                <select-value placeholder="Default join role" />
                            </select-trigger>
                            <select-content>
                                <select-item
                                    v-for="item in roleItems"
                                    :key="item.value"
                                    :value="item.value"
                                    :data-testid="`room-settings-join-role-option-${item.value}`"
                                >
                                    {{ item.label }}
                                </select-item>
                            </select-content>
                        </ui-select>
                    </div>
                    <p class="flex justify-between text-xs text-muted-foreground">
                        <span>
                            Admission version{{ ' ' }}
                            {{ security.admissionVersion }}
                        </span>
                        <span>
                            password updated
                            <instant-text
                                :value="security.joinPasswordUpdatedAt"
                                kind="local"
                                empty="never"
                            />
                        </span>
                    </p>
                </div>
            </tabs-content>
            <tabs-content value="playback" force-mount class="min-h-0 flex-1 overflow-y-auto">
                <div class="flex flex-col gap-2 pt-2">
                    <div v-if="isOwner || isSiteAdmin" class="row-2">
                        <span
                            class="text-sm font-semibold text-foreground"
                            id="youtube-iframe-label"
                        >
                            YouTube player
                        </span>
                        <ui-select
                            :model-value="youtubeDraft"
                            :disabled="settingsPending"
                            @update:model-value="onYoutubeSelect"
                        >
                            <select-trigger
                                class="ml-auto w-36"
                                aria-labelledby="youtube-iframe-label"
                                data-testid="room-settings-youtube-select"
                            >
                                <select-value placeholder="YouTube player" />
                            </select-trigger>
                            <select-content>
                                <select-item
                                    v-for="item in youtubeItems"
                                    :key="item.value"
                                    :value="item.value"
                                >
                                    {{ item.label }}
                                </select-item>
                            </select-content>
                        </ui-select>
                    </div>
                    <settings-separator v-if="isOwner" />
                    <room-sponsor-block-settings v-if="isOwner" :controller="controller" />
                </div>
            </tabs-content>
            <settings-separator v-if="canDeleteProp" />
            <section v-if="canDeleteProp" class="shrink-0 space-y-2" aria-labelledby="danger-zone">
                <h3 id="danger-zone" class="text-sm font-semibold text-foreground">Danger zone</h3>
                <ui-button
                    type="button"
                    variant="destructive"
                    data-testid="room-settings-delete-button"
                    @click="onDelete"
                >
                    <trash2 class="size-3.5" aria-hidden="true" />
                    Delete room
                </ui-button>
            </section>
        </ui-tabs>
    </section>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.room-settings-head {
    @apply mb-2 flex items-center justify-between gap-2;
}
</style>
