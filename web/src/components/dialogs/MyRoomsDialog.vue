<script setup lang="ts">
  import UBadge from '@nuxt/ui/components/Badge.vue'
  import UModal from '@nuxt/ui/components/Modal.vue'
  import { storeToRefs } from 'pinia'
  import { computed } from 'vue'
  import { useMyRoomsStore } from '../../stores/my-rooms'
  import { roomTitle } from '../../utils/roomTitle'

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
  <u-modal
    :open="isOpen"
    title="My rooms"
    description="Every room your account owns, newest first."
    @update:open="onOpenChange"
  >
    <template #body>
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
              <span class="block truncate text-sm font-medium">{{
                roomTitle(room.roomId, room.displayName)
              }}</span>
              <span
                v-if="room.displayName"
                class="block truncate font-mono text-xs text-muted-foreground"
              >
                {{ room.roomId }}
              </span>
              <span class="block text-xs text-muted-foreground">
                {{ formatDate(room.createdAt) }} · {{ room.defaultJoinRole }}
              </span>
            </span>
            <u-badge v-if="room.hasPassword" color="neutral" variant="subtle">Protected</u-badge>
            <u-badge v-if="!room.permanent" color="neutral" variant="outline">Temporary</u-badge>
          </router-link>
        </li>
      </ul>
    </template>
  </u-modal>
</template>
