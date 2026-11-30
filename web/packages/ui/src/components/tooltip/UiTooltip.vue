<script setup lang="ts">
defineOptions({ name: 'UiTooltip' });
import {
    type TooltipRootEmits,
    type TooltipRootProps,
    TooltipRoot,
    useForwardPropsEmits,
} from 'reka-ui';

const props = defineProps<TooltipRootProps>();
const emits = defineEmits<TooltipRootEmits>();

const forwarded = useForwardPropsEmits(props, emits);
</script>

<template>
    <tooltip-root v-slot="slotProps" data-uipkge data-slot="tooltip" v-bind="forwarded">
        <slot v-bind="slotProps" />
    </tooltip-root>
</template>
