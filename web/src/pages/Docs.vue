<script setup lang="ts">
    import { ApiReference } from '@scalar/api-reference';
    import '@scalar/api-reference/style.css';

    // Both API documents, served by the backend from the committed exports:
    // the HTTP OpenAPI document and the WebSocket AsyncAPI document.
    const configuration = {
        sources: [
            { title: 'HTTP', url: '/api/openapi.yaml' },
            { title: 'WebSocket', url: '/api/asyncapi.yaml' },
        ],
    };
</script>

<template>
    <div class="min-h-[70dvh]">
        <api-reference :configuration="configuration" />
    </div>
</template>
