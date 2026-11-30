<script setup lang="ts">
defineOptions({ name: 'UiSelect' });
import {
    type SelectRootEmits,
    type SelectRootProps,
    SelectRoot,
    useForwardPropsEmits,
} from 'reka-ui';

const props = defineProps<SelectRootProps>();
const emits = defineEmits<SelectRootEmits>();

const forwarded = useForwardPropsEmits(props, emits);
</script>

<template>
    <select-root v-slot="slotProps" data-uipkge data-slot="select" v-bind="forwarded">
        <slot v-bind="slotProps" />
    </select-root>
</template>
