// Action-log panel: the full room action log from room:snapshot, // newest first, with no filters.
Read-only; no mutations are sent from the log.
<script setup lang="ts">
    import type { ActionLogController } from '../../composables/useActionLog';
    import LogList from './LogList.vue';

    // embedded: the sidebar's own Logs tab, which needs no count line.
    const props = defineProps<{ controller: ActionLogController; embedded?: boolean }>();
</script>

<template>
    <section class="flex min-h-0 flex-col gap-2" aria-label="action log" data-testid="action-log">
        <p v-if="!props.embedded" class="meta-muted">
            {{ props.controller.entries.value.length }} actions
        </p>
        <log-list :entries="props.controller.entries.value" />
    </section>
</template>
