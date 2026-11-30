<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import type { DialogTitleProps } from 'reka-ui';
import { DialogTitle } from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const props = defineProps<DialogTitleProps & { class?: HTMLAttributes['class'] }>();

const delegatedProps = reactiveOmit(props, 'class');
</script>

<template>
    <dialog-title
        data-uipkge
        data-slot="sheet-title"
        :class="cn('font-semibold text-foreground', props.class)"
        v-bind="delegatedProps"
    >
        <slot />
    </dialog-title>
</template>
