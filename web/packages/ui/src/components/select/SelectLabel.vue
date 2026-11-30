<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { type SelectLabelProps, SelectLabel } from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const { class: className } = defineProps<SelectLabelProps & { class?: HTMLAttributes['class'] }>();
</script>

<template>
    <select-label
        data-uipkge
        data-slot="select-label"
        :class="cn('p-2 text-xs text-muted-foreground', className)"
    >
        <slot />
    </select-label>
</template>
