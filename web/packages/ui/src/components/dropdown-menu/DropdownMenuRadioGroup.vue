<script setup lang="ts">
import {
    type DropdownMenuRadioGroupEmits,
    type DropdownMenuRadioGroupProps,
    DropdownMenuRadioGroup,
    useForwardPropsEmits,
} from 'reka-ui';

const props = defineProps<DropdownMenuRadioGroupProps>();
const emits = defineEmits<DropdownMenuRadioGroupEmits>();

const forwarded = useForwardPropsEmits(props, emits);
</script>

<template>
    <dropdown-menu-radio-group data-uipkge data-slot="dropdown-menu-radio-group" v-bind="forwarded">
        <slot />
    </dropdown-menu-radio-group>
</template>
