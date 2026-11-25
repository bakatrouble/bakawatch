<script setup lang="ts">
    // Skeleton rows for a list that is still loading. The label names the list for
    // assistive tech; no text is drawn. The pulse stops under reduced motion.
    import USkeleton from '@nuxt/ui/components/Skeleton.vue';

    const props = withDefaults(
        defineProps<{
            label: string;
            rows?: number;
            rowClass?: string;
        }>(),
        { rows: 3, rowClass: 'h-12' },
    );
</script>

<template>
    <div class="space-y-2" role="status" :aria-label="props.label">
        <u-skeleton
            v-for="index in props.rows"
            :key="index"
            class="w-full motion-reduce:animate-none"
            :class="props.rowClass"
            aria-hidden="true"
        />
    </div>
</template>
