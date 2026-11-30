<script setup lang="ts">
import { type SelectGroupProps, SelectGroup } from 'reka-ui';

const props = defineProps<SelectGroupProps>();
</script>

<template>
    <select-group data-uipkge data-slot="select-group" v-bind="$props">
        <slot />
    </select-group>
</template>
