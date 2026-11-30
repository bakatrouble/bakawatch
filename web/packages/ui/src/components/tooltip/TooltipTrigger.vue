<script setup lang="ts">
import { type TooltipTriggerProps, TooltipTrigger } from 'reka-ui';

const props = defineProps<TooltipTriggerProps>();
</script>

<template>
    <tooltip-trigger data-uipkge data-slot="tooltip-trigger" v-bind="$props">
        <slot />
    </tooltip-trigger>
</template>
