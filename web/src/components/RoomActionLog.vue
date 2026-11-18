// Room action-log section (PLAN §2.4): owns the useActionLog controller // for the room socket and
renders the read-only LogPanel inside a // collapsible section, so Room.vue stays under the 400-line
cap. When // embedded as the side-panel Logs tab the page passes default-open.
<script setup lang="ts">
  import { ref } from 'vue'
  import { useActionLog } from '../composables/useActionLog'
  import type { RoomSocket } from '../realtime/ws'
  import LogPanel from './LogPanel.vue'

  const props = defineProps<{ socket: RoomSocket; defaultOpen?: boolean }>()

  const log = useActionLog(props.socket)
  const open = ref(props.defaultOpen ?? false)
</script>

<template>
  <section class="flex min-h-0 flex-col" aria-label="action log section">
    <button
      class="flex w-full items-center justify-between gap-2 rounded-lg px-1 py-1 text-left"
      type="button"
      :aria-expanded="open"
      @click="open = !open"
    >
      <h2 class="text-sm font-semibold">Action log ({{ log.entries.value.length }})</h2>
      <span class="text-xs text-muted-foreground">{{ open ? 'Hide' : 'Show' }}</span>
    </button>
    <log-panel
      v-if="open"
      :controller="log"
      @update:category="log.category.value = $event"
      @update:actor="log.actor.value = $event"
      @update:search="log.search.value = $event"
      @update:time-preset="log.timePreset.value = $event"
      @clear="log.clearFilters()"
    />
  </section>
</template>
