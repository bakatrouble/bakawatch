<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import type { HTMLAttributes } from 'vue';

const { class: className } = defineProps<{
    class?: HTMLAttributes['class'];
}>();
</script>

<template>
    <div
        data-uipkge
        data-slot="card-action"
        :class="cn('col-start-2 row-span-2 row-start-1 self-start justify-self-end', className)"
    >
        <slot />
    </div>
</template>
