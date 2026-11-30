<script setup lang="ts">
import { DialogTrigger } from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const { asChild: asChildProp, class: className } = defineProps<{
    class?: HTMLAttributes['class'];
    asChild?: boolean;
    dialog?: unknown;
}>();
</script>

<template>
    <dialog-trigger
        data-uipkge
        data-slot="dialog-trigger"
        :class="className"
        :as-child="asChildProp"
    >
        <slot />
    </dialog-trigger>
</template>
