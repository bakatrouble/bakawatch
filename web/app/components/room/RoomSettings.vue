// Room settings form in three tabs: General (display name, slug), Security (join password, //
default join role, admission info) and Playback (YouTube player, SponsorBlock). The tabs // keep
every panel mounted, so drafts survive a tab switch and switching needs no request. All // sends go
through the useRoomSecurity controller prop, like PlaylistPanel does.
<script setup lang="ts">
    import { computed, ref, watch } from 'vue';
    import { Badge } from '@/components/ui/badge';
    import { Button as UiButton } from '@/components/ui/button';
    import { Input as UiInput } from '@/components/ui/input';
    import {
        SelectContent,
        SelectItem,
        SelectTrigger,
        SelectValue,
        Select as UiSelect,
    } from '@/components/ui/select';
    import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
    import type {
        DefaultJoinRole,
        RoomSecurityController,
        YoutubeIframeOverride,
    } from '../../composables/useRoomSecurity';
    import { formatInstantLocal } from '../../utils/instant';
    import RoomSponsorBlockSettings from './RoomSponsorBlockSettings.vue';

    const props = withDefaults(
        defineProps<{
            controller: RoomSecurityController;
            isOwner?: boolean;
            // A site admin may change the YouTube mode without owning the room.
            isSiteAdmin?: boolean;
            signedIn?: boolean;
        }>(),
        { isOwner: true, isSiteAdmin: false, signedIn: false },
    );

    const security = computed(() => props.controller.security.value);
    const settingsError = computed(() => props.controller.settingsError.value);
    const settingsPending = computed(() => props.controller.settingsPending.value);
    const password = ref('');
    const roleDraft = ref<DefaultJoinRole>(security.value.defaultJoinRole);
    const youtubeDraft = ref<'on' | 'off' | 'default'>(
        toYoutubeDraft(props.controller.youtubeIframeOverride.value),
    );
    // Pre-filled with the current name; blank clears to the slug.
    const nameDraft = ref(props.controller.displayName.value ?? '');
    // Pre-filled with the current slug; saving moves the room and
    // makes it permanent. Only the signed-in owner sees this field.
    const slugDraft = ref(props.controller.slug.value ?? '');

    watch(
        () => props.controller.displayName.value,
        (name) => {
            nameDraft.value = name ?? '';
        },
    );

    watch(
        () => props.controller.slug.value,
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
        () => props.controller.youtubeIframeOverride.value,
        (override) => {
            youtubeDraft.value = toYoutubeDraft(override);
        },
    );

    function toYoutubeDraft(override: YoutubeIframeOverride): 'on' | 'off' | 'default' {
        return override === true ? 'on' : override === false ? 'off' : 'default';
    }

    const roleItems = [
        { label: 'guest', value: 'guest' },
        { label: 'Co-host', value: 'cohost' },
    ];

    const youtubeItems = [
        { label: 'IFrame player', value: 'on' },
        { label: 'Proxy / HLS', value: 'off' },
        { label: 'Server default', value: 'default' },
    ];

    async function onSetPassword(): Promise<void> {
        if (await props.controller.setPassword(password.value)) {
            password.value = '';
        }
    }

    async function onSaveName(): Promise<void> {
        await props.controller.setDisplayName(nameDraft.value);
    }

    async function onSaveSlug(): Promise<void> {
        await props.controller.setSlug(slugDraft.value);
    }

    async function onClearPassword(): Promise<void> {
        await props.controller.clearPassword();
    }

    async function onRoleSelect(value: unknown): Promise<void> {
        if (value === 'guest' || value === 'cohost') {
            roleDraft.value = value;
            await props.controller.setDefaultRole(value);
        }
    }

    async function onYoutubeSelect(value: unknown): Promise<void> {
        if (value === 'on' || value === 'off' || value === 'default') {
            youtubeDraft.value = value;
            await props.controller.setYoutubeIframe(
                value === 'on' ? true : value === 'off' ? false : null,
            );
        }
    }

    function formatUpdatedAt(value: string | null): string {
        return value ? formatInstantLocal(value) : 'never';
    }
</script>

<template>
    <section class="flex flex-col gap-2" aria-label="room settings">
        <!-- Only the owner has a General and a Security tab; everyone who opens the
             panel has Playback (the owner or a site admin changes the YouTube mode).
             Panels stay mounted (force-mount), so drafts survive a tab switch. -->
        <tabs :default-value="props.isOwner ? 'general' : 'playback'" class="w-full gap-0">
            <tabs-list>
                <tabs-trigger v-if="isOwner" value="general">General</tabs-trigger>
                <tabs-trigger v-if="isOwner" value="security">Security</tabs-trigger>
                <tabs-trigger value="playback">Playback</tabs-trigger>
            </tabs-list>
            <tabs-content v-if="isOwner" value="general" force-mount>
                <div class="flex flex-col gap-2 pt-2">
                    <template v-if="isOwner">
                        <div class="flex gap-2">
                            <ui-input
                                v-model="nameDraft"
                                type="text"
                                placeholder="Room display name"
                                aria-label="room display name"
                                maxlength="64"
                                :disabled="settingsPending"
                            />
                            <ui-button
                                type="button"
                                :disabled="settingsPending"
                                @click="onSaveName"
                            >
                                Save name
                            </ui-button>
                        </div>
                        <p class="text-xs text-muted-foreground">
                            Shown in the header and My rooms instead of the room id. Blank clears
                            back to the id. Only the owner can change it.
                        </p>
                    </template>
                    <template v-if="isOwner && signedIn">
                        <div class="flex gap-2">
                            <ui-input
                                v-model="slugDraft"
                                type="text"
                                placeholder="Room slug"
                                aria-label="room slug"
                                maxlength="128"
                                :disabled="settingsPending"
                            />
                            <ui-button
                                type="button"
                                :disabled="settingsPending"
                                @click="onSaveSlug"
                            >
                                Save slug
                            </ui-button>
                        </div>
                        <p class="text-xs text-muted-foreground">
                            Moves the room to this address and makes it permanent. Letters, numbers,
                            dashes and underscores, up to 128 characters.
                        </p>
                    </template>
                </div>
            </tabs-content>
            <tabs-content v-if="isOwner" value="security" force-mount>
                <div class="flex flex-col gap-2 pt-2">
                    <div class="room-settings-head">
                        <h2 class="text-sm font-semibold">Room security</h2>
                        <badge :variant="security.joinPasswordEnabled ? 'default' : 'secondary'">
                            {{ security.joinPasswordEnabled ? 'Password on' : 'No password' }}
                        </badge>
                    </div>
                    <p v-if="isOwner" class="text-xs text-muted-foreground">
                        Only the owner can change the password and default role. Guests join with
                        the password when one is set.
                    </p>
                    <div v-if="isOwner" class="flex gap-2">
                        <ui-input
                            v-model="password"
                            type="password"
                            placeholder="New join password"
                            aria-label="new join password"
                            :disabled="settingsPending"
                        />
                        <ui-button type="button" :disabled="password === ''" @click="onSetPassword">
                            Set password
                        </ui-button>
                        <ui-button
                            type="button"
                            variant="outline"
                            :disabled="!security.joinPasswordEnabled"
                            @click="onClearPassword"
                        >
                            Clear
                        </ui-button>
                    </div>
                    <div v-if="isOwner" class="row-2">
                        <span class="text-xs text-muted-foreground" id="default-join-role-label"
                            >Default join role</span
                        >
                        <ui-select
                            :model-value="roleDraft"
                            :disabled="settingsPending"
                            @update:model-value="onRoleSelect"
                        >
                            <select-trigger class="w-36" aria-labelledby="default-join-role-label">
                                <select-value placeholder="Default join role" />
                            </select-trigger>
                            <select-content>
                                <select-item
                                    v-for="item in roleItems"
                                    :key="item.value"
                                    :value="item.value"
                                >
                                    {{ item.label }}
                                </select-item>
                            </select-content>
                        </ui-select>
                    </div>
                    <p class="text-xs text-muted-foreground">
                        Admission version {{ security.admissionVersion }} • password updated
                        {{ formatUpdatedAt(security.joinPasswordUpdatedAt) }}
                    </p>
                </div>
            </tabs-content>
            <tabs-content value="playback" force-mount>
                <div class="flex flex-col gap-2 pt-2">
                    <div v-if="isOwner || isSiteAdmin" class="row-2">
                        <span class="text-xs text-muted-foreground" id="youtube-iframe-label"
                            >YouTube player</span
                        >
                        <ui-select
                            :model-value="youtubeDraft"
                            :disabled="settingsPending"
                            @update:model-value="onYoutubeSelect"
                        >
                            <select-trigger class="w-36" aria-labelledby="youtube-iframe-label">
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
                    <room-sponsor-block-settings v-if="isOwner" :controller="controller" />
                </div>
            </tabs-content>
        </tabs>
        <p v-if="settingsError !== ''" class="text-sm text-destructive">{{ settingsError }}</p>
    </section>
</template>

<style scoped>
    @reference "../../style.css";

    .room-settings-head {
        @apply mb-2 flex items-center justify-between gap-2;
    }
</style>
