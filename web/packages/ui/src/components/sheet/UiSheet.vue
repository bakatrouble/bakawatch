<script setup lang="ts">
defineOptions({ name: 'UiSheet' });
import {
    type DialogRootEmits,
    type DialogRootProps,
    DialogRoot,
    useForwardPropsEmits,
} from 'reka-ui';

const props = defineProps<DialogRootProps>();
const emits = defineEmits<DialogRootEmits>();

const forwarded = useForwardPropsEmits(props, emits);
</script>

<template>
    <dialog-root v-slot="slotProps" data-uipkge data-slot="sheet" v-bind="forwarded">
        <slot v-bind="slotProps" />
    </dialog-root>
</template>
