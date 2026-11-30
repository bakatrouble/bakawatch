<script setup lang="ts">
import { UiSkeleton } from '@bakawatch/ui/components/skeleton/index.ts';
// UiSkeleton rows for a list that is still loading. The label names the list for
// assistive tech; no text is drawn. The pulse stops under reduced motion.

const {
    label: labelProp,
    rowClass: rowClassProp = 'h-12',
    rows: rowsProp = 3,
} = defineProps<{
    label: string;
    rows?: number;
    rowClass?: string;
}>();
</script>

<template>
    <div class="space-y-2" role="status" :aria-label="labelProp">
        <ui-skeleton
            v-for="index in rowsProp"
            :key="index"
            class="w-full motion-reduce:animate-none"
            :class="rowClassProp"
            aria-hidden="true"
        />
    </div>
</template>
