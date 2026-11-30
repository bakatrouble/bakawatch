<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import type { HTMLAttributes } from 'vue';

const props = defineProps<{ class?: HTMLAttributes['class'] }>();
</script>

<template>
    <div
        data-uipkge
        data-slot="sheet-footer"
        :class="cn('mt-auto flex flex-col gap-2 p-4', props.class)"
    >
        <slot />
    </div>
</template>
