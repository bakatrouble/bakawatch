<script setup lang="ts">
    import { useRoute } from 'vue-router';

    const route = useRoute();
    const tab = (path: string) =>
        route.path === path
            ? 'rounded px-2 py-1 bg-muted font-medium text-foreground'
            : 'rounded px-2 py-1 text-muted-foreground hover:text-foreground';
</script>

<template>
    <nav
        class="flex items-center justify-between border-b border-border px-4 py-2 text-sm"
        aria-label="API reference"
    >
        <router-link to="/" class="hover:text-foreground">← back to index</router-link>
        <div class="flex items-center gap-1" role="tablist" aria-label="API">
            <router-link to="/docs/rest" role="tab" :class="tab('/docs/rest')"
                >REST API</router-link
            >
            <router-link to="/docs/ws" role="tab" :class="tab('/docs/ws')">WebSocket</router-link>
        </div>
    </nav>
</template>
