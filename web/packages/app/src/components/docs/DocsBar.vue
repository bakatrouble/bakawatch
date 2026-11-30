<script setup lang="ts">
import { useRoute } from 'vue-router';

const route = useRoute();

const tabs = [
    { label: 'Scalar REST', to: '/docs/scalar/rest' },
    { label: 'Scalar WebSocket', to: '/docs/scalar/ws' },
    { label: 'Redoc REST', to: '/docs/redoc/rest' },
    { label: 'Redoc WebSocket', to: '/docs/redoc/ws' },
];

const tab = (path: string) =>
    route.path === path
        ? 'rounded px-2 py-1 bg-muted font-medium text-foreground'
        : 'rounded px-2 py-1 text-muted-foreground hover:text-foreground';
</script>

<template>
    <nav
        class="flex flex-wrap items-center justify-between gap-2 border-b border-border px-4 py-2 text-sm"
        aria-label="API reference"
    >
        <router-link to="/" class="hover:text-foreground">← back to index</router-link>
        <div class="flex flex-wrap items-center gap-1" role="tablist" aria-label="API">
            <router-link
                v-for="item in tabs"
                :key="item.to"
                :to="item.to"
                role="tab"
                :class="tab(item.to)"
            >
                {{ item.label }}
            </router-link>
        </div>
    </nav>
</template>
