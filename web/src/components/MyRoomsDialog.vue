<script setup lang="ts">
  import { storeToRefs } from 'pinia'
  import { computed } from 'vue'
  import { Badge as UiBadge } from '@/components/ui/badge'
  import {
    Dialog as UiDialog,
    DialogContent as UiDialogContent,
    DialogDescription as UiDialogDescription,
    DialogHeader as UiDialogHeader,
    DialogTitle as UiDialogTitle,
  } from '@/components/ui/dialog'
  import { useMyRoomsStore } from '../stores/my-rooms'

  const props = defineProps<{ open: boolean }>()
  const emit = defineEmits<(event: 'update:open', value: boolean) => void>()

  const store = useMyRoomsStore()
  const { rooms, loading, error } = storeToRefs(store)

  const isOpen = computed({
    get: () => props.open,
    set: (value: boolean) => emit('update:open', value),
  })

  function onOpenChange(next: boolean): void {
    emit('update:open', next)
  }

  function close(): void {
    emit('update:open', false)
  }

  function formatDate(createdAt: number): string {
    return new Date(createdAt).toLocaleString()
  }
</script>

<template>
  <ui-dialog :open="isOpen" @update:open="onOpenChange">
    <ui-dialog-content aria-label="my rooms">
      <ui-dialog-header>
        <ui-dialog-title>My rooms</ui-dialog-title>
        <ui-dialog-description> Every room your account owns, newest first. </ui-dialog-description>
      </ui-dialog-header>
      <p v-if="loading" class="py-4 text-center text-sm text-muted-foreground">Loading rooms…</p>
      <p v-else-if="error !== null" class="py-4 text-center text-sm text-destructive">
        {{ error }}
      </p>
      <p v-else-if="rooms.length === 0" class="py-4 text-center text-sm text-muted-foreground">
        You do not own any rooms yet.
      </p>
      <ul v-else class="max-h-80 space-y-1 overflow-y-auto">
        <li v-for="room in rooms" :key="room.roomId">
          <router-link
            :to="{ name: 'room', params: { id: room.roomId } }"
            class="flex items-center justify-between gap-2 rounded px-2 py-2 hover:bg-muted"
            @click="close"
          >
            <span class="min-w-0">
              <span class="block truncate font-mono text-sm">{{ room.roomId }}</span>
              <span class="block text-xs text-muted-foreground">
                {{ formatDate(room.createdAt) }} · {{ room.defaultJoinRole }}
              </span>
            </span>
            <ui-badge v-if="room.hasPassword" variant="secondary">Protected</ui-badge>
          </router-link>
        </li>
      </ul>
    </ui-dialog-content>
  </ui-dialog>
</template>
