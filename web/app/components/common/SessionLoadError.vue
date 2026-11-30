<script setup lang="ts">
    // Shown in place of a page's loading text when GET /api/me failed; Retry
    // asks the page to load the session and connect again.
    defineEmits<{ retry: [] }>();
</script>

<template>
    <div role="alert" class="session-load-error">
        <p>Could not load your session.</p>
        <button
            type="button"
            class="session-load-retry"
            data-testid="session-load-retry"
            @click="$emit('retry')"
        >
            Retry
        </button>
    </div>
</template>

<style scoped>
    @reference "../../style.css";

    .session-load-error {
        @apply flex flex-col items-center gap-2 p-4 text-center text-sm text-muted-foreground;
    }

    .session-load-retry {
        @apply rounded border border-border px-3 py-1 text-foreground;
    }
</style>
