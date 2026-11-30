<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import type { HTMLAttributes } from 'vue';

const { class: className } = defineProps<{
    class?: HTMLAttributes['class'];
}>();
</script>

<template>
    <p
        data-uipkge
        data-slot="card-description"
        :class="cn('text-sm text-muted-foreground', className)"
    >
        <slot />
    </p>
</template>
