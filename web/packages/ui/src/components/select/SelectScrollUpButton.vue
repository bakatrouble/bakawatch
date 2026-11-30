<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { ChevronUp } from '@lucide/vue';
import { reactiveOmit } from '@vueuse/core';
import type { SelectScrollUpButtonProps } from 'reka-ui';
import { SelectScrollUpButton, useForwardProps } from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const props = defineProps<SelectScrollUpButtonProps & { class?: HTMLAttributes['class'] }>();

const delegatedProps = reactiveOmit(props, 'class');

const forwardedProps = useForwardProps(delegatedProps);
</script>

<template>
    <select-scroll-up-button
        data-uipkge
        data-slot="select-scroll-up-button"
        v-bind="forwardedProps"
        :class="cn('flex cursor-default items-center justify-center py-1', props.class)"
    >
        <slot>
            <chevron-up class="size-4" aria-hidden="true" />
        </slot>
    </select-scroll-up-button>
</template>
