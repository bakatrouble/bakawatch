// Room action-log section: owns the useActionLog controller for the room socket and renders the //
read-only LogPanel inside a collapsible section. Embedded (the sidebar's Logs tab), it renders //
the LogPanel alone: no section header, no toggle, no count line.
<script setup lang="ts">
import { ref } from 'vue';

import { useActionLog } from '../../composables/useActionLog';
import LogPanel from './LogPanel.vue';

const { defaultOpen: defaultOpenProp, embedded: embeddedProp } = defineProps<{
    defaultOpen?: boolean;
    embedded?: boolean;
}>();

const log = useActionLog();
const open = ref(defaultOpenProp ?? false);
</script>

<template>
    <log-panel v-if="embeddedProp" class="min-h-0 flex-1" :controller="log" embedded />
    <section v-else class="flex min-h-0 flex-col" aria-label="action log section">
        <button
            class="room-action-log-toggle"
            type="button"
            :aria-expanded="open"
            @click="open = !open"
        >
            <h2 class="text-sm font-semibold">Action log ({{ log.entries.value.length }})</h2>
            <span class="text-xs text-muted-foreground">{{ open ? 'Hide' : 'Show' }}</span>
        </button>
        <log-panel v-if="open" class="min-h-0 flex-1" :controller="log" />
    </section>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.room-action-log-toggle {
    @apply flex w-full items-center justify-between gap-2 rounded-lg p-1 text-left;
}
</style>
