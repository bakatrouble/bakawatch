// Room top bar (reference layout): brand, room slug with a "Copy room // link" button, then
icon-style controls for Embeds, Settings and // panel visibility, a Playlist/Logs segmented toggle,
the Control QR // trigger for owner/moderator identities, and the owner/admin delete // action (PLAN
§2.10). Emits only; the page owns every dialog and the socket.
<script setup lang="ts">
  import {
    CheckIcon,
    CodeXmlIcon,
    CopyIcon,
    ListVideoIcon,
    PanelRightCloseIcon,
    PanelRightOpenIcon,
    ScrollTextIcon,
    SettingsIcon,
    Trash2Icon,
  } from '@lucide/vue'
  import { ref } from 'vue'
  import { Button as UiButton } from '@/components/ui/button'
  import ControlQrDialog from './ControlQrDialog.vue'

  const props = defineProps<{
    slug: string
    roomId: string
    canDelete: boolean
    canMutate: boolean
    canSettings: boolean
    panelOpen: boolean
    panelTab: 'playlist' | 'logs'
  }>()

  const emit = defineEmits<{
    (e: 'delete-click'): void
    (e: 'settings-click'): void
    (e: 'toggle-panel'): void
    (e: 'update:tab', value: 'playlist' | 'logs'): void
  }>()

  const copied = ref(false)

  async function copyRoomLink(): Promise<void> {
    try {
      await navigator.clipboard.writeText(`${window.location.origin}/room/${props.slug}`)
      copied.value = true
    } catch {
      copied.value = false
    }
  }
</script>

<template>
  <div class="flex flex-wrap items-center gap-x-2 gap-y-2">
    <router-link to="/" class="text-sm font-semibold tracking-tight text-foreground">
      bakasync
    </router-link>
    <span class="hidden h-4 w-px bg-border sm:block" aria-hidden="true" />
    <h1 class="min-w-0 flex-1 truncate text-sm font-semibold text-foreground">
      Room {{ props.slug }}
    </h1>
    <ui-button type="button" variant="outline" size="sm" @click="copyRoomLink">
      <copy-icon v-if="!copied" class="size-3.5" aria-hidden="true" />
      <check-icon v-else class="size-3.5" aria-hidden="true" />
      {{ copied ? 'Copied' : 'Copy room link' }}
    </ui-button>
    <div class="flex items-center gap-1.5">
      <control-qr-dialog v-if="props.canMutate" :room-id="props.roomId" />
      <router-link
        :to="{ name: 'embed', params: { id: props.roomId } }"
        class="inline-flex h-7 items-center gap-1 rounded-md border border-border px-2.5 text-[0.8rem] font-medium text-foreground hover:bg-muted"
      >
        <code-xml-icon class="size-3.5" aria-hidden="true" />
        Embeds
      </router-link>
      <ui-button
        v-if="props.canSettings"
        type="button"
        variant="outline"
        size="icon-sm"
        aria-label="Settings"
        title="Settings"
        @click="emit('settings-click')"
      >
        <settings-icon class="size-4" aria-hidden="true" />
      </ui-button>
      <ui-button
        type="button"
        variant="outline"
        size="icon-sm"
        :aria-label="props.panelOpen ? 'Hide panel' : 'Show panel'"
        :title="props.panelOpen ? 'Hide panel' : 'Show panel'"
        :aria-pressed="props.panelOpen"
        @click="emit('toggle-panel')"
      >
        <panel-right-close-icon v-if="props.panelOpen" class="size-4" aria-hidden="true" />
        <panel-right-open-icon v-else class="size-4" aria-hidden="true" />
      </ui-button>
      <div class="flex items-center gap-0.5 rounded-lg border border-border p-0.5">
        <ui-button
          type="button"
          :variant="props.panelTab === 'playlist' ? 'secondary' : 'ghost'"
          size="sm"
          :aria-pressed="props.panelTab === 'playlist'"
          @click="emit('update:tab', 'playlist')"
        >
          <list-video-icon class="size-3.5" aria-hidden="true" />
          Playlist
        </ui-button>
        <ui-button
          type="button"
          :variant="props.panelTab === 'logs' ? 'secondary' : 'ghost'"
          size="sm"
          :aria-pressed="props.panelTab === 'logs'"
          @click="emit('update:tab', 'logs')"
        >
          <scroll-text-icon class="size-3.5" aria-hidden="true" />
          Logs
        </ui-button>
      </div>
      <ui-button
        v-if="props.canDelete"
        type="button"
        variant="destructive"
        size="sm"
        @click="emit('delete-click')"
      >
        <trash2-icon class="size-3.5" aria-hidden="true" />
        Delete room
      </ui-button>
    </div>
  </div>
</template>
