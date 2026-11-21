<script setup lang="ts">
    import { ApiReference } from '@scalar/api-reference';
    import '@scalar/api-reference/style.css';

    import DocsBar from '../components/docs/DocsBar.vue';

    // WebSocket document, served by the backend from the committed export.
    const configuration = { url: '/api/asyncapi.yaml' };
</script>

<template>
    <div class="min-h-[70dvh]">
        <docs-bar />
        <api-reference :configuration="configuration" />
    </div>
</template>
