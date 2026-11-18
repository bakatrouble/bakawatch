// Room settings dialog: opens the owner-only RoomSettings panel from // the top bar Settings
button. Rendered only for the owner (the room page // gates it with v-if), like the old inline
section did.
<script setup lang="ts">
  import { Button as UiButton } from '@/components/ui/button'
  import {
    Dialog as UiDialog,
    DialogContent as UiDialogContent,
    DialogDescription as UiDialogDescription,
    DialogFooter as UiDialogFooter,
    DialogHeader as UiDialogHeader,
    DialogTitle as UiDialogTitle,
  } from '@/components/ui/dialog'
  import type { RoomSecurityController } from '../composables/useRoomSecurity'
  import RoomSettings from './RoomSettings.vue'

  const props = defineProps<{
    controller: RoomSecurityController
    open: boolean
    isOwner?: boolean
  }>()

  const emit = defineEmits<{ close: [] }>()

  function onOpenChange(open: boolean): void {
    if (!open) {
      emit('close')
    }
  }
</script>

<template>
  <ui-dialog :open="props.open" @update:open="onOpenChange">
    <ui-dialog-content class="max-h-[80vh] overflow-y-auto sm:max-w-lg" aria-label="room settings">
      <ui-dialog-header>
        <ui-dialog-title>Room settings</ui-dialog-title>
        <ui-dialog-description>
          Join password, default join role, and YouTube player for this room.
        </ui-dialog-description>
      </ui-dialog-header>
      <room-settings :controller="props.controller" :is-owner="props.isOwner ?? true" />
      <ui-dialog-footer>
        <ui-button type="button" variant="secondary" @click="emit('close')"> Done </ui-button>
      </ui-dialog-footer>
    </ui-dialog-content>
  </ui-dialog>
</template>
