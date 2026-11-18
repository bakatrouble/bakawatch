// Action-log panel (PLAN §2.4): the room action log from room:snapshot // with
category/actor/search/time filters. Read-only for everyone; no // mutations are sent from the log.
<script setup lang="ts">
  import type { ActionCategory, ActionLogController, TimePreset } from '../composables/useActionLog'
  import LogFilters from './LogFilters.vue'
  import LogList from './LogList.vue'

  const props = defineProps<{ controller: ActionLogController }>()

  const emit = defineEmits<{
    (e: 'update:category', value: 'all' | ActionCategory): void
    (e: 'update:actor', value: string): void
    (e: 'update:search', value: string): void
    (e: 'update:time-preset', value: TimePreset): void
    (e: 'clear'): void
  }>()
</script>

<template>
  <section class="flex min-h-0 flex-col gap-2" aria-label="action log">
    <p class="shrink-0 text-xs text-muted-foreground">
      {{ props.controller.filtered.value.length }} of {{ props.controller.entries.value.length }}
    </p>
    <log-filters
      :category="props.controller.category.value"
      :actor="props.controller.actor.value"
      :search="props.controller.search.value"
      :time-preset="props.controller.timePreset.value"
      :actors="props.controller.actors.value"
      @update:category="emit('update:category', $event)"
      @update:actor="emit('update:actor', $event)"
      @update:search="emit('update:search', $event)"
      @update:time-preset="emit('update:time-preset', $event)"
      @clear="emit('clear')"
    />
    <log-list :entries="props.controller.filtered.value" />
  </section>
</template>
