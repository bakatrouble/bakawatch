<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import {
    type DropdownMenuContentEmits,
    type DropdownMenuContentProps,
    DropdownMenuContent,
    DropdownMenuPortal,
    useForwardPropsEmits,
} from 'reka-ui';
import type { HTMLAttributes } from 'vue';

import { dropdownMenuContentVariants } from './dropdown-menu-content.variants.ts';

defineOptions({
    inheritAttrs: false,
});

const props = withDefaults(
    defineProps<
        DropdownMenuContentProps & { class?: HTMLAttributes['class'] } & {
            to?: string | HTMLElement;
        }
    >(),
    {
        sideOffset: 4,
    },
);
const emits = defineEmits<DropdownMenuContentEmits>();

const delegatedProps = reactiveOmit(props, 'class', 'side');

const forwarded = useForwardPropsEmits(delegatedProps, emits);
</script>

<template>
    <dropdown-menu-portal :to="props.to">
        <dropdown-menu-content
            data-uipkge
            data-slot="dropdown-menu-content"
            v-bind="{ ...$attrs, ...forwarded, side: props.side }"
            :class="cn(dropdownMenuContentVariants({ side: props.side }), props.class)"
        >
            <slot />
        </dropdown-menu-content>
    </dropdown-menu-portal>
</template>
