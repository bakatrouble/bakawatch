<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { Check } from '@lucide/vue';
import { reactiveOmit } from '@vueuse/core';
import type { SelectItemProps } from 'reka-ui';
import { SelectItem, SelectItemIndicator, SelectItemText, useForwardProps } from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const props = defineProps<SelectItemProps & { class?: HTMLAttributes['class'] }>();

const delegatedProps = reactiveOmit(props, 'class');

const forwardedProps = useForwardProps(delegatedProps);
</script>

<template>
    <select-item
        data-uipkge
        data-slot="select-item"
        v-bind="forwardedProps"
        :class="
            cn(
                'focus:bg-accent focus:text-accent-foreground [&_svg:not([class*=text-])]:text-muted-foreground relative flex w-full cursor-default items-center gap-2 rounded-sm py-1.5 pr-8 pl-2 text-sm outline-hidden select-none data-disabled:pointer-events-none data-[disabled]:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*=size-])]:size-4 *:[span]:last:flex *:[span]:last:items-center *:[span]:last:gap-2',
                props.class,
            )
        "
    >
        <span class="absolute right-2 flex size-3.5 items-center justify-center">
            <select-item-indicator>
                <slot name="indicator-icon">
                    <check class="size-4" aria-hidden="true" />
                </slot>
            </select-item-indicator>
        </span>

        <select-item-text>
            <slot />
        </select-item-text>
    </select-item>
</template>
