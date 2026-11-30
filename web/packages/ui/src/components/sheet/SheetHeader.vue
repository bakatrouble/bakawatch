<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import type { HTMLAttributes } from 'vue';

const { class: className } = defineProps<{ class?: HTMLAttributes['class'] }>();
</script>

<template>
    <div data-uipkge data-slot="sheet-header" :class="cn('flex flex-col gap-1.5 p-4', className)">
        <slot />
    </div>
</template>
