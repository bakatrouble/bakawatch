// Action-log filter bar: category select (from the action prefix), // actor select (by user id or
username), free-text search over action // and actor name, and a time-range preset select. Emits
per-field // updates; the parent owns the filter state.
<script setup lang="ts">
  import { Button as UiButton } from '@/components/ui/button'
  import { Input as UiInput } from '@/components/ui/input'
  import {
    Select as UiSelect,
    SelectContent as UiSelectContent,
    SelectItem as UiSelectItem,
    SelectTrigger as UiSelectTrigger,
    SelectValue as UiSelectValue,
  } from '@/components/ui/select'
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

  function onCategorySelect(value: unknown): void {
    emit('update:category', value as 'all' | ActionCategory)
  }

  function onActorSelect(value: unknown): void {
    emit('update:actor', value as string)
  }

  function onTimePresetSelect(value: unknown): void {
    emit('update:time-preset', value as TimePreset)
  }

  function timePresetLabel(preset: TimePreset): string {
    switch (preset) {
      case 'last-5m':
        return 'Last 5 min'
      case 'last-hour':
        return 'Last hour'
      default:
        return 'All time'
    }
  }
</script>

<template>
  <div class="mb-2 grid grid-cols-2 gap-2 text-sm">
    <div class="flex flex-col gap-1">
      <span class="text-xs text-muted-foreground">Category</span>
      <ui-select :model-value="props.category" @update:model-value="onCategorySelect">
        <ui-select-trigger class="w-full" aria-label="filter by category">
          <ui-select-value placeholder="All categories" />
        </ui-select-trigger>
        <ui-select-content>
          <ui-select-item value="all">All categories</ui-select-item>
          <ui-select-item v-for="name in ACTION_CATEGORIES" :key="name" :value="name">
            {{ name }}
          </ui-select-item>
        </ui-select-content>
      </ui-select>
    </div>
    <div class="flex flex-col gap-1">
      <span class="text-xs text-muted-foreground">Actor</span>
      <ui-select :model-value="props.actor" @update:model-value="onActorSelect">
        <ui-select-trigger class="w-full" aria-label="filter by actor">
          <ui-select-value placeholder="All actors" />
        </ui-select-trigger>
        <ui-select-content>
          <ui-select-item value="all">All actors</ui-select-item>
          <ui-select-item v-for="option in props.actors" :key="option.value" :value="option.value">
            {{ option.label }}
          </ui-select-item>
        </ui-select-content>
      </ui-select>
    </div>
    <label class="flex flex-col gap-1" for="log-search">
      <span class="text-xs text-muted-foreground">Search</span>
      <ui-input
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
      <ui-select :model-value="props.timePreset" @update:model-value="onTimePresetSelect">
        <ui-select-trigger class="w-full" aria-label="filter by time range">
          <ui-select-value placeholder="All time" />
        </ui-select-trigger>
        <ui-select-content>
          <ui-select-item value="all">{{ timePresetLabel('all') }}</ui-select-item>
          <ui-select-item value="last-5m">{{ timePresetLabel('last-5m') }}</ui-select-item>
          <ui-select-item value="last-hour">{{ timePresetLabel('last-hour') }}</ui-select-item>
        </ui-select-content>
      </ui-select>
    </div>
    <ui-button
      class="col-span-2"
      type="button"
      variant="secondary"
      size="sm"
      @click="emit('clear')"
    >
      Clear filters
    </ui-button>
  </div>
</template>
