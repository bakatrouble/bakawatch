<script setup lang="ts">
import { type DialogCloseProps, DialogClose } from 'reka-ui';

const props = defineProps<DialogCloseProps>();
</script>

<template>
    <dialog-close data-uipkge data-slot="dialog-close" v-bind="$props">
        <slot />
    </dialog-close>
</template>
