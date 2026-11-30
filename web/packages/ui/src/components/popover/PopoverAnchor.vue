<script setup lang="ts">
import { type PopoverAnchorProps, PopoverAnchor } from 'reka-ui';

const props = defineProps<PopoverAnchorProps>();
</script>

<template>
    <popover-anchor data-uipkge data-slot="popover-anchor" v-bind="$props">
        <slot />
    </popover-anchor>
</template>
