<script setup lang="ts">
import type { DialogTriggerProps } from 'reka-ui';
import { DialogTrigger } from 'reka-ui';

const props = defineProps<DialogTriggerProps>();
</script>

<template>
    <dialog-trigger data-uipkge data-slot="sheet-trigger" v-bind="props">
        <slot />
    </dialog-trigger>
</template>
