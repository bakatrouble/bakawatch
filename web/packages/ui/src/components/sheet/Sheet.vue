<script setup lang="ts">
import type { DialogRootEmits, DialogRootProps } from 'reka-ui';
import { DialogRoot, useForwardPropsEmits } from 'reka-ui';

const props = defineProps<DialogRootProps>();
const emits = defineEmits<DialogRootEmits>();

const forwarded = useForwardPropsEmits(props, emits);
</script>

<template>
    <dialog-root v-slot="slotProps" data-uipkge data-slot="sheet" v-bind="forwarded">
        <slot v-bind="slotProps" />
    </dialog-root>
</template>
