<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { ChevronDown } from '@lucide/vue';
import { reactiveOmit } from '@vueuse/core';
import type { SelectScrollDownButtonProps } from 'reka-ui';
import { SelectScrollDownButton, useForwardProps } from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const props = defineProps<SelectScrollDownButtonProps & { class?: HTMLAttributes['class'] }>();

const delegatedProps = reactiveOmit(props, 'class');

const forwardedProps = useForwardProps(delegatedProps);
</script>

<template>
    <select-scroll-down-button
        data-uipkge
        data-slot="select-scroll-down-button"
        v-bind="forwardedProps"
        :class="cn('flex cursor-default items-center justify-center py-1', props.class)"
    >
        <slot>
            <chevron-down class="size-4" aria-hidden="true" />
        </slot>
    </select-scroll-down-button>
</template>
