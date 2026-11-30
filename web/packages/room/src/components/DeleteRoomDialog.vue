// Confirmation dialog for room deletion: the typed text must // equal the room slug before
confirming. The typed value is emitted so the // caller sends exactly what the user typed; a server
400 confirm_mismatch // comes back as `serverError` and keeps the dialog open.
<script setup lang="ts">
import { useErrorToast } from '@bakawatch/core/composables/useErrorToast.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import {
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
    UiDialog,
} from '@bakawatch/ui/components/dialog/index.ts';
import { UiInput } from '@bakawatch/ui/components/input/index.ts';
import { computed, ref } from 'vue';

const {
    busy,
    serverError: serverErrorProp,
    slug,
} = defineProps<{ slug: string; busy: boolean; serverError?: string }>();
useErrorToast(() => serverErrorProp ?? '', 'Delete room');

const emit = defineEmits<{
    (e: 'close'): void;
    (e: 'confirm', value: string): void;
}>();

const typed = ref('');

const matches = computed(() => typed.value.trim() === slug);

function onOpenChange(open: boolean): void {
    if (!open) {
        emit('close');
    }
}

function onConfirm(): void {
    if (matches.value && !busy) {
        emit('confirm', typed.value.trim());
    }
}
</script>

<template>
    <ui-dialog :open="true" @update:open="onOpenChange">
        <dialog-content data-testid="delete-room-dialog">
            <dialog-header>
                <dialog-title>{{ `Delete room “${slug}”?` }}</dialog-title>
                <dialog-description>
                    Type the room slug to confirm. This removes the room, its playlist, and its
                    local media. This cannot be undone.
                </dialog-description>
            </dialog-header>
            <ui-input
                v-model="typed"
                class="w-full"
                type="text"
                placeholder="room slug"
                aria-label="confirm slug"
                data-testid="room-delete-slug"
            />

            <dialog-footer>
                <ui-button type="button" variant="secondary" @click="emit('close')">
                    Cancel
                </ui-button>
                <ui-button
                    type="button"
                    variant="destructive"
                    data-testid="room-delete-confirm"
                    :disabled="!matches || busy"
                    @click="onConfirm"
                >
                    {{ busy ? 'Deleting...' : 'Delete room' }}
                </ui-button>
            </dialog-footer>
        </dialog-content>
    </ui-dialog>
</template>
