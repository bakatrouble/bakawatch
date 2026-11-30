<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import type { DropdownMenuSeparatorProps } from 'reka-ui';
import { DropdownMenuSeparator } from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const props = defineProps<
    DropdownMenuSeparatorProps & {
        class?: HTMLAttributes['class'];
    }
>();

const delegatedProps = reactiveOmit(props, 'class');
</script>

<template>
    <dropdown-menu-separator
        data-uipkge
        data-slot="dropdown-menu-separator"
        v-bind="delegatedProps"
        :class="cn('-mx-1 my-1 h-px bg-border', props.class)"
    />
</template>
