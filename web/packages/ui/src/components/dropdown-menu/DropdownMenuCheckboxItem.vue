<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { Check } from '@lucide/vue';
import { reactiveOmit } from '@vueuse/core';
import {
    type DropdownMenuCheckboxItemProps,
    DropdownMenuCheckboxItem,
    DropdownMenuItemIndicator,
    useForwardPropsEmits,
} from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const props = defineProps<DropdownMenuCheckboxItemProps & { class?: HTMLAttributes['class'] }>();
const emits = defineEmits<{
    select: [event: Event];
    'update:modelValue': [payload: boolean];
}>();

const delegatedProps = reactiveOmit(props, 'class');

const forwarded = useForwardPropsEmits(delegatedProps, emits);
</script>

<template>
    <dropdown-menu-checkbox-item
        data-uipkge
        data-slot="dropdown-menu-checkbox-item"
        v-bind="forwarded"
        :class="
            cn(
                'focus:bg-accent focus:text-accent-foreground focus-visible:ring-ring relative flex cursor-default items-center gap-2 rounded-sm py-1.5 pr-2 pl-8 text-sm outline-hidden select-none focus-visible:ring-2 focus-visible:ring-inset data-disabled:pointer-events-none data-[disabled]:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*=size-])]:size-4',
                props.class,
            )
        "
    >
        <span class="pointer-events-none absolute left-2 flex size-3.5 items-center justify-center">
            <dropdown-menu-item-indicator>
                <slot name="indicator-icon">
                    <check class="size-4" aria-hidden="true" />
                </slot>
            </dropdown-menu-item-indicator>
        </span>
        <slot />
    </dropdown-menu-checkbox-item>
</template>
