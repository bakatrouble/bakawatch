<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import type { HTMLAttributes } from 'vue';

interface Props {
    class?: HTMLAttributes['class'];
    tag?: string;
}

const { class: className, tag: tagProp = 'div' } = defineProps<Props>();
</script>

<template>
    <component
        :is="tagProp"
        data-uipkge
        data-slot="skeleton-group"
        :class="cn('space-y-2', className)"
    >
        <slot />
    </component>
</template>
