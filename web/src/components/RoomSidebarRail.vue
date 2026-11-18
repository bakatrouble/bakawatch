// Collapsed room-sidebar rail: expand control plus playlist/logs tab icons.
<script setup lang="ts">
  import { ListVideoIcon, PanelRightOpenIcon, ScrollTextIcon } from '@lucide/vue'
  import UButton from '@nuxt/ui/components/Button.vue'

  const props = defineProps<{ panelTab: 'playlist' | 'logs' }>()

  const emit = defineEmits<{
    (e: 'expand'): void
    (e: 'select-tab', value: 'playlist' | 'logs'): void
  }>()
</script>

<template>
  <div class="flex items-center gap-1 p-2 lg:flex-col">
    <u-button
      type="button"
      color="neutral"
      variant="ghost"
      square
      size="sm"
      aria-label="Show panel"
      title="Show panel"
      @click="emit('expand')"
    >
      <panel-right-open-icon class="size-4" aria-hidden="true" />
    </u-button>
    <u-button
      type="button"
      color="neutral"
      variant="ghost"
      square
      size="sm"
      aria-label="Show playlist"
      title="Playlist"
      :aria-pressed="props.panelTab === 'playlist'"
      @click="emit('select-tab', 'playlist')"
    >
      <list-video-icon class="size-4" aria-hidden="true" />
    </u-button>
    <u-button
      type="button"
      color="neutral"
      variant="ghost"
      square
      size="sm"
      aria-label="Show logs"
      title="Logs"
      :aria-pressed="props.panelTab === 'logs'"
      @click="emit('select-tab', 'logs')"
    >
      <scroll-text-icon class="size-4" aria-hidden="true" />
    </u-button>
  </div>
</template>
