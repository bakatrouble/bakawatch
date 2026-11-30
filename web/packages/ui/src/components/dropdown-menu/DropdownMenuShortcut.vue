<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import type { HTMLAttributes } from 'vue';

const { class: className } = defineProps<{
    class?: HTMLAttributes['class'];
}>();
</script>

<template>
    <span
        data-uipkge
        data-slot="dropdown-menu-shortcut"
        :class="cn('ml-auto text-xs tracking-widest text-muted-foreground', className)"
    >
        <slot />
    </span>
</template>
