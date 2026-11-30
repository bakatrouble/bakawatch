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
        data-slot="alert-description"
        :class="
            cn('text-sm leading-relaxed text-muted-foreground [&_p]:leading-relaxed', className)
        "
    >
        <slot />
    </div>
</template>
