<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import type { HTMLAttributes } from 'vue';

const { as: asProp, class: className } = defineProps<{
    as?: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6' | 'div';
    class?: HTMLAttributes['class'];
}>();
</script>

<template>
    <component
        :is="asProp ?? 'h5'"
        data-uipkge
        data-slot="alert-title"
        :class="cn('mb-1 text-sm leading-none font-medium tracking-tight', className)"
    >
        <slot />
    </component>
</template>
