// Confirmation dialog for room deletion (PLAN §2.10): the typed text must // equal the room slug
before confirming. The typed value is emitted so the // caller sends exactly what the user typed; a
server 400 confirm_mismatch // comes back as `serverError` and keeps the dialog open.
<script setup lang="ts">
    import UButton from '@nuxt/ui/components/Button.vue';
    import UInput from '@nuxt/ui/components/Input.vue';
    import UModal from '@nuxt/ui/components/Modal.vue';
    import { computed, ref } from 'vue';

    const props = defineProps<{ slug: string; busy: boolean; serverError?: string }>();

    const emit = defineEmits<{
        (e: 'close'): void;
        (e: 'confirm', value: string): void;
    }>();

    const typed = ref('');

    const matches = computed(() => typed.value.trim() === props.slug);

    function onOpenChange(open: boolean): void {
        if (!open) {
            emit('close');
        }
    }

    function onConfirm(): void {
        if (matches.value && !props.busy) {
            emit('confirm', typed.value.trim());
        }
    }
</script>

<template>
    <u-modal
        :open="true"
        :title="`Delete room “${props.slug}”?`"
        description="Type the room slug to confirm. This removes the room, its playlist, and its local media. This cannot be undone."
        @update:open="onOpenChange"
    >
        <template #body>
            <u-input
                v-model="typed"
                class="w-full"
                type="text"
                placeholder="room slug"
                aria-label="confirm slug"
            />
            <p v-if="props.serverError" class="mt-2 text-sm text-red-400">
                {{ props.serverError }}
            </p>
        </template>
        <template #footer>
            <u-button type="button" color="neutral" variant="subtle" @click="emit('close')">
                Cancel
            </u-button>
            <u-button
                type="button"
                color="error"
                :disabled="!matches || props.busy"
                @click="onConfirm"
            >
                {{ props.busy ? 'Deleting…' : 'Delete room' }}
            </u-button>
        </template>
    </u-modal>
</template>
