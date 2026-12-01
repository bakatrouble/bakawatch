<script setup lang="ts">
import { computed } from 'vue';

import { useBuildRevision } from '../composables/useBuildRevision';

const revision = useBuildRevision();
// The footer shows seven characters, git's default short revision.
const short = computed(() => revision.value.slice(0, 7));
</script>

<template>
    <span class="build-revision" :title="`build ${revision}`">{{ short }}</span>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.build-revision {
    @apply font-mono ml-2;
}
</style>
