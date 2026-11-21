<script setup lang="ts">
    import { useRoute } from 'vue-router';

    const props = withDefaults(defineProps<{ base?: string }>(), { base: '/docs' });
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
            <router-link :to="`${props.base}/rest`" role="tab" :class="tab(`${props.base}/rest`)"
                >REST API</router-link
            >
            <router-link :to="`${props.base}/ws`" role="tab" :class="tab(`${props.base}/ws`)"
                >WebSocket</router-link
            >
        </div>
    </nav>
</template>
