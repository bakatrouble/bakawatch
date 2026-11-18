// Owner room security settings (PLAN §2.4): join password set/clear, a // default join role select,
and the read-only admission fields. Rendered // only for the owner (the room page gates it with
v-if); all sends go // through the useRoomSecurity controller prop, like PlaylistPanel does.
<script setup lang="ts">
  import { computed, ref, watch } from 'vue'
  import { Badge as UiBadge } from '@/components/ui/badge'
  import { Button as UiButton } from '@/components/ui/button'
  import { Input as UiInput } from '@/components/ui/input'
  import {
    Select as UiSelect,
    SelectContent as UiSelectContent,
    SelectItem as UiSelectItem,
    SelectTrigger as UiSelectTrigger,
    SelectValue as UiSelectValue,
  } from '@/components/ui/select'
  import type {
    DefaultJoinRole,
    RoomSecurityController,
    YoutubeIframeOverride,
  } from '../composables/useRoomSecurity'

  const props = withDefaults(
    defineProps<{ controller: RoomSecurityController; isOwner?: boolean }>(),
    { isOwner: true },
  )

  const security = computed(() => props.controller.security.value)
  const settingsError = computed(() => props.controller.settingsError.value)
  const settingsPending = computed(() => props.controller.settingsPending.value)
  const password = ref('')
  const roleDraft = ref<DefaultJoinRole>(security.value.defaultJoinRole)
  const youtubeDraft = ref<'on' | 'off' | 'default'>(
    toYoutubeDraft(props.controller.youtubeIframeOverride.value),
  )

  watch(
    () => security.value.defaultJoinRole,
    (role) => {
      roleDraft.value = role
    },
  )

  watch(
    () => props.controller.youtubeIframeOverride.value,
    (override) => {
      youtubeDraft.value = toYoutubeDraft(override)
    },
  )

  function toYoutubeDraft(override: YoutubeIframeOverride): 'on' | 'off' | 'default' {
    return override === true ? 'on' : override === false ? 'off' : 'default'
  }

  function onSetPassword(): void {
    if (props.controller.setPassword(password.value)) {
      password.value = ''
    }
  }

  function onClearPassword(): void {
    props.controller.clearPassword()
  }

  function onRoleSelect(value: unknown): void {
    if (value === 'guest' || value === 'moderator') {
      roleDraft.value = value
      props.controller.setDefaultRole(value)
    }
  }

  function onYoutubeSelect(value: unknown): void {
    if (value === 'on' || value === 'off' || value === 'default') {
      youtubeDraft.value = value
      props.controller.setYoutubeIframe(value === 'on' ? true : value === 'off' ? false : null)
    }
  }

  function formatUpdatedAt(value: string | null): string {
    if (!value) {
      return 'never'
    }
    const time = new Date(value).getTime()
    return Number.isNaN(time) ? value : new Date(time).toLocaleString()
  }
</script>

<template>
  <section class="flex flex-col gap-2" aria-label="room security">
    <div class="mb-2 flex items-center justify-between gap-2">
      <h2 class="text-sm font-semibold">Room security</h2>
      <ui-badge :variant="security.joinPasswordEnabled ? 'default' : 'secondary'">
        {{ security.joinPasswordEnabled ? 'Password on' : 'No password' }}
      </ui-badge>
    </div>
    <p v-if="isOwner" class="mb-2 text-xs text-muted-foreground">
      Only the owner can change these. Guests join with the password when one is set.
    </p>
    <div v-if="isOwner" class="mb-2 flex gap-2">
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
    <div v-if="isOwner" class="mb-2 flex items-center gap-2">
      <span class="text-xs text-muted-foreground" id="default-join-role-label"
        >Default join role</span
      >
      <ui-select
        :model-value="roleDraft"
        :disabled="settingsPending"
        @update:model-value="onRoleSelect"
      >
        <ui-select-trigger class="w-36" aria-labelledby="default-join-role-label">
          <ui-select-value placeholder="Default join role" />
        </ui-select-trigger>
        <ui-select-content>
          <ui-select-item value="guest">guest</ui-select-item>
          <ui-select-item value="moderator">moderator</ui-select-item>
        </ui-select-content>
      </ui-select>
    </div>
    <div class="mb-2 flex items-center gap-2">
      <span class="text-xs text-muted-foreground" id="youtube-iframe-label">YouTube player</span>
      <ui-select
        :model-value="youtubeDraft"
        :disabled="settingsPending"
        @update:model-value="onYoutubeSelect"
      >
        <ui-select-trigger class="w-36" aria-labelledby="youtube-iframe-label">
          <ui-select-value placeholder="YouTube player" />
        </ui-select-trigger>
        <ui-select-content>
          <ui-select-item value="on">IFrame player</ui-select-item>
          <ui-select-item value="off">Proxy / HLS</ui-select-item>
          <ui-select-item value="default">Server default</ui-select-item>
        </ui-select-content>
      </ui-select>
    </div>
    <p class="text-xs text-muted-foreground">
      Admission version {{ security.admissionVersion }} • password updated
      {{ formatUpdatedAt(security.joinPasswordUpdatedAt) }}
    </p>
    <p v-if="settingsError !== ''" class="mt-2 text-sm text-destructive">{{ settingsError }}</p>
  </section>
</template>
