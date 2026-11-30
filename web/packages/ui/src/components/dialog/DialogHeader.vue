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
        data-slot="dialog-header"
        :class="cn('flex flex-col gap-2 text-center sm:text-left', className)"
    >
        <slot />
    </div>
</template>
