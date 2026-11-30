<script setup lang="ts">
import { type PopoverTriggerProps, PopoverTrigger } from 'reka-ui';

const props = defineProps<PopoverTriggerProps>();
</script>

<template>
    <popover-trigger data-uipkge data-slot="popover-trigger" v-bind="$props">
        <slot />
    </popover-trigger>
</template>
