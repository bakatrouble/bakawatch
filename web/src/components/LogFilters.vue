// Action-log filter bar: category select (from the action prefix), // actor select (by user id or
username), free-text search over action // and actor name, and a time-range preset select. Emits
per-field // updates; the parent owns the filter state.
<script setup lang="ts">
  import UButton from '@nuxt/ui/components/Button.vue'
  import UInput from '@nuxt/ui/components/Input.vue'
  import USelect from '@nuxt/ui/components/Select.vue'
  import { computed } from 'vue'
  import type { ActorOption, TimePreset } from '../composables/useActionLog'
  import { ACTION_CATEGORIES, type ActionCategory } from '../composables/useActionLog'

  const props = defineProps<{
    category: string
    actor: string
    search: string
    timePreset: TimePreset
    actors: ActorOption[]
  }>()

  const emit = defineEmits<{
    (e: 'update:category', value: 'all' | ActionCategory): void
    (e: 'update:actor', value: string): void
    (e: 'update:search', value: string): void
    (e: 'update:time-preset', value: TimePreset): void
    (e: 'clear'): void
  }>()

  const categoryItems = computed(() => [
    { label: 'All categories', value: 'all' },
    ...ACTION_CATEGORIES.map((name) => ({ label: name, value: name })),
  ])

  const actorItems = computed(() => [
    { label: 'All actors', value: 'all' },
    ...props.actors.map((option) => ({ label: option.label, value: option.value })),
  ])

  const timePresetItems = [
    { label: 'All time', value: 'all' },
    { label: 'Last 5 min', value: 'last-5m' },
    { label: 'Last hour', value: 'last-hour' },
  ]

  function onCategorySelect(value: unknown): void {
    emit('update:category', value as 'all' | ActionCategory)
  }

  function onActorSelect(value: unknown): void {
    emit('update:actor', value as string)
  }

  function onTimePresetSelect(value: unknown): void {
    emit('update:time-preset', value as TimePreset)
  }
</script>

<template>
  <div class="mb-2 grid grid-cols-2 gap-2 text-sm">
    <div class="flex flex-col gap-1">
      <span class="text-xs text-muted-foreground">Category</span>
      <u-select
        :model-value="props.category"
        :items="categoryItems"
        class="w-full"
        placeholder="All categories"
        aria-label="filter by category"
        @update:model-value="onCategorySelect"
      />
    </div>
    <div class="flex flex-col gap-1">
      <span class="text-xs text-muted-foreground">Actor</span>
      <u-select
        :model-value="props.actor"
        :items="actorItems"
        class="w-full"
        placeholder="All actors"
        aria-label="filter by actor"
        @update:model-value="onActorSelect"
      />
    </div>
    <label class="flex flex-col gap-1" for="log-search">
      <span class="text-xs text-muted-foreground">Search</span>
      <u-input
        id="log-search"
        type="text"
        placeholder="action or actor name"
        :model-value="props.search"
        aria-label="search actions"
        @update:model-value="emit('update:search', $event as string)"
      />
    </label>
    <div class="flex flex-col gap-1">
      <span class="text-xs text-muted-foreground">Time range</span>
      <u-select
        :model-value="props.timePreset"
        :items="timePresetItems"
        class="w-full"
        placeholder="All time"
        aria-label="filter by time range"
        @update:model-value="onTimePresetSelect"
      />
    </div>
    <u-button
      class="col-span-2"
      type="button"
      color="neutral"
      variant="subtle"
      size="sm"
      @click="emit('clear')"
    >
      Clear filters
    </u-button>
  </div>
</template>
