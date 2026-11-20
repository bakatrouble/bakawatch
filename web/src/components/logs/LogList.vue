// Action-log list: newest-first rows with local time, actor name, // action, and the error when
set. Read-only; the server caps the length.
<script setup lang="ts">
    import { describeAction } from '../../composables/actionLogLabel';
    import { type ActionLogEntry, formatLogTime } from '../../composables/useActionLog';

    const props = defineProps<{ entries: ActionLogEntry[] }>();

    function actorLabel(entry: ActionLogEntry): string {
        return entry.actorUsername ?? entry.actorUserId ?? 'System';
    }
</script>

<template>
    <ul v-if="props.entries.length > 0" class="min-h-0 flex-1 space-y-1 overflow-y-auto text-sm">
        <li
            v-for="entry in props.entries"
            :key="entry.id"
            class="rounded-lg border border-border bg-muted/40 px-2 py-1.5"
        >
            <div class="flex flex-wrap items-baseline gap-x-2">
                <span class="shrink-0 font-mono text-xs text-muted-foreground">{{
                    formatLogTime(entry.at)
                }}</span>
                <span class="shrink-0 text-xs text-muted-foreground">{{ actorLabel(entry) }}</span>
                <span
                    class="min-w-0 flex-1 break-words text-card-foreground"
                    :title="entry.action"
                    >{{
                        describeAction(entry)
                    }}</span
                >
            </div>
            <p v-if="entry.error" class="mt-0.5 pl-1 text-xs text-destructive">{{ entry.error }}</p>
        </li>
    </ul>
    <p v-else class="text-sm text-muted-foreground">No log entries yet.</p>
</template>
