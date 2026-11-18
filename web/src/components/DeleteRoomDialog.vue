// Confirmation dialog for room deletion (PLAN §2.10): the typed text must // equal the room slug
before confirming. The typed value is emitted so the // caller sends exactly what the user typed; a
server 400 confirm_mismatch // comes back as `serverError` and keeps the dialog open.
<script setup lang="ts">
  import { computed, ref } from 'vue'
  import { Button as UiButton } from '@/components/ui/button'
  import {
    Dialog as UiDialog,
    DialogContent as UiDialogContent,
    DialogDescription as UiDialogDescription,
    DialogFooter as UiDialogFooter,
    DialogHeader as UiDialogHeader,
    DialogTitle as UiDialogTitle,
  } from '@/components/ui/dialog'
  import { Input as UiInput } from '@/components/ui/input'

  const props = defineProps<{ slug: string; busy: boolean; serverError?: string }>()

  const emit = defineEmits<{
    (e: 'close'): void
    (e: 'confirm', value: string): void
  }>()

  const typed = ref('')

  const matches = computed(() => typed.value.trim() === props.slug)

  function onOpenChange(open: boolean): void {
    if (!open) {
      emit('close')
    }
  }

  function onConfirm(): void {
    if (matches.value && !props.busy) {
      emit('confirm', typed.value.trim())
    }
  }
</script>

<template>
  <ui-dialog :open="true" @update:open="onOpenChange">
    <ui-dialog-content aria-label="delete room">
      <ui-dialog-header>
        <ui-dialog-title>Delete room “{{ props.slug }}”?</ui-dialog-title>
        <ui-dialog-description>
          Type the room slug to confirm. This removes the room, its playlist, and its local media.
          This cannot be undone.
        </ui-dialog-description>
      </ui-dialog-header>
      <ui-input
        v-model="typed"
        class="w-full rounded border border-gray-600 bg-gray-800 px-2 py-1"
        type="text"
        placeholder="room slug"
        aria-label="confirm slug"
      />
      <p v-if="props.serverError" class="mt-2 text-sm text-red-400">{{ props.serverError }}</p>
      <ui-dialog-footer>
        <ui-button class="rounded bg-gray-700 px-3 py-1" type="button" @click="emit('close')">
          Cancel
        </ui-button>
        <ui-button
          class="rounded bg-red-700 px-3 py-1 disabled:opacity-50"
          type="button"
          :disabled="!matches || props.busy"
          @click="onConfirm"
        >
          {{ props.busy ? 'Deleting…' : 'Delete room' }}
        </ui-button>
      </ui-dialog-footer>
    </ui-dialog-content>
  </ui-dialog>
</template>
