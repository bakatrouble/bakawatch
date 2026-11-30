<script setup lang="ts">
    import { APP_REVISION, APP_REVISION_SHORT } from '../../build-info';
</script>

<template>
    <span class="build-revision" :title="`build ${APP_REVISION}`">{{ APP_REVISION_SHORT }}</span>
</template>

<style scoped>
    @reference "../../style.css";

    .build-revision {
        @apply font-mono ml-2;
    }
</style>
