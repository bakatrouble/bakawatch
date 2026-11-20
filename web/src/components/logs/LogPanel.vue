// Action-log panel (PLAN §2.4): the full room action log from room:snapshot, // newest first, with
no filters. Read-only; no mutations are sent from the log.
<script setup lang="ts">
    import type { ActionLogController } from '../../composables/useActionLog';
    import LogList from './LogList.vue';

    const props = defineProps<{ controller: ActionLogController }>();
</script>

<template>
    <section class="flex min-h-0 flex-col gap-2" aria-label="action log">
        <p class="shrink-0 text-xs text-muted-foreground">
            {{ props.controller.entries.value.length }} actions
        </p>
        <log-list :entries="props.controller.entries.value" />
    </section>
</template>
