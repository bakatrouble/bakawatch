// Room top bar (reference layout): brand, room slug with a "Copy room // link" button, then
icon-style controls for Embeds, Settings and // panel visibility, a Playlist/Logs segmented toggle,
the Control QR // trigger for owner/moderator identities, and the owner/admin delete // action (PLAN
§2.10). Emits only; the page owns every dialog and the socket.
<script setup lang="ts">
  import {
    CheckIcon,
    CopyIcon,
    PanelRightCloseIcon,
    PanelRightOpenIcon,
    SettingsIcon,
    Trash2Icon,
  } from '@lucide/vue'
  import UButton from '@nuxt/ui/components/Button.vue'
  import { type ComponentPublicInstance, computed, nextTick, ref } from 'vue'
  import { useCopiedFlag } from '../composables/useCopiedFlag'
  import EmbedsPopover from './EmbedsPopover.vue'

  const props = defineProps<{
    slug: string
    roomId: string
    canDelete: boolean
    canMutate: boolean
    canSettings: boolean
    panelOpen: boolean
    paused: boolean | null
    mediaName: string
  }>()

  const emit = defineEmits<{
    (e: 'delete-click'): void
    (e: 'settings-click'): void
    (e: 'toggle-panel'): void
  }>()

  const { copied, set: setCopied } = useCopiedFlag()
  const copyButton = ref<ComponentPublicInstance | null>(null)
  const playbackLabel = computed(() => {
    if (props.paused === null) {
      return 'Idle'
    }
    return props.paused ? 'Paused' : 'Playing'
  })

  // Switches the label and animates the button width from the old size to
  // the new one (the labels differ in length).
  function changeCopied(next: boolean): void {
    const el = copyButton.value?.$el as HTMLElement | undefined
    const from = el?.offsetWidth ?? 0
    setCopied(next)
    void nextTick(() => {
      if (el === undefined || from === 0) {
        return
      }
      el.style.width = 'auto'
      const to = el.offsetWidth
      if (to === from) {
        el.style.width = ''
        return
      }
      el.style.transition = 'none'
      el.style.width = `${from}px`
      void el.offsetWidth
      el.style.transition = 'width 200ms ease'
      el.style.width = `${to}px`
      el.addEventListener(
        'transitionend',
        () => {
          el.style.width = ''
          el.style.transition = ''
        },
        { once: true },
      )
    })
  }

  async function copyRoomLink(): Promise<void> {
    try {
      await navigator.clipboard.writeText(`${window.location.origin}/room/${props.slug}`)
      changeCopied(true)
    } catch {
      changeCopied(false)
    }
  }
</script>

<template>
  <div class="flex flex-wrap items-center gap-x-2 gap-y-2">
    <router-link to="/" class="text-sm font-semibold tracking-tight text-foreground">
      bakasync
    </router-link>
    <span class="hidden h-4 w-px bg-border sm:block" aria-hidden="true" />
    <h1 class="min-w-0 truncate text-sm font-semibold text-foreground">Room {{ props.slug }}</h1>
    <u-button
      ref="copyButton"
      type="button"
      color="neutral"
      variant="outline"
      size="sm"
      @click="copyRoomLink"
    >
      <copy-icon v-if="!copied" class="size-3.5" aria-hidden="true" />
      <check-icon v-else class="size-3.5" aria-hidden="true" />
      {{ copied ? 'Copied' : 'Copy room link' }}
    </u-button>
    <div class="flex min-w-0 flex-1 items-center gap-2 text-sm">
      <span
        class="shrink-0 rounded-full border border-border px-2 py-0.5 text-xs text-muted-foreground"
      >
        {{ playbackLabel }}
      </span>
      <span class="min-w-0 truncate text-muted-foreground">{{ props.mediaName }}</span>
    </div>
    <div class="flex items-center gap-1.5">
      <embeds-popover :room-id="props.roomId" :can-mutate="props.canMutate" />
      <u-button
        v-if="props.canSettings"
        type="button"
        color="neutral"
        variant="outline"
        square
        size="sm"
        aria-label="Settings"
        title="Settings"
        @click="emit('settings-click')"
      >
        <settings-icon class="size-4" aria-hidden="true" />
      </u-button>
      <u-button
        type="button"
        color="neutral"
        variant="outline"
        square
        size="sm"
        :aria-label="props.panelOpen ? 'Hide panel' : 'Show panel'"
        :title="props.panelOpen ? 'Hide panel' : 'Show panel'"
        :aria-pressed="props.panelOpen"
        @click="emit('toggle-panel')"
      >
        <panel-right-close-icon v-if="props.panelOpen" class="size-4" aria-hidden="true" />
        <panel-right-open-icon v-else class="size-4" aria-hidden="true" />
      </u-button>
      <u-button
        v-if="props.canDelete"
        type="button"
        color="error"
        size="sm"
        @click="emit('delete-click')"
      >
        <trash2-icon class="size-3.5" aria-hidden="true" />
        Delete room
      </u-button>
    </div>
  </div>
</template>
