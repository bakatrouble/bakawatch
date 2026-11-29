<script setup lang="ts">
    import { DialogTrigger } from 'reka-ui';
    import type { HTMLAttributes } from 'vue';

    const props = defineProps<{
        class?: HTMLAttributes['class'];
        asChild?: boolean;
        dialog?: any;
    }>();
</script>

<template>
    <DialogTrigger
        data-uipkge
        data-slot="dialog-trigger"
        :class="props.class"
        :as-child="props.asChild"
    >
        <slot />
    </DialogTrigger>
</template>
