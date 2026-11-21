<script setup lang="ts">
    import { init } from 'redoc/bundles/redoc.standalone.js';
    import { onMounted, onUnmounted, ref } from 'vue';

    import DocsBar from '../components/docs/DocsBar.vue';

    // WebSocket document, served by the backend from the committed export.
    const el = ref<HTMLElement | null>(null);
    let root: { unmount: () => void } | null = null;

    onMounted(() => {
        if (el.value) {
            root = init('/api/asyncapi.yaml', { disableTelemetry: true }, el.value);
        }
    });

    onUnmounted(() => {
        root?.unmount();
        root = null;
    });
</script>

<template>
    <div class="min-h-[70dvh]">
        <docs-bar base="/docs2" />
        <div ref="el" />
    </div>
</template>
