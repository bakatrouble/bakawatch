<script setup lang="ts">
defineOptions({ name: 'UiSeparator' });
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import { type SeparatorProps, Separator } from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const props = withDefaults(defineProps<SeparatorProps & { class?: HTMLAttributes['class'] }>(), {
    decorative: true,
    orientation: 'horizontal',
});

const delegatedProps = reactiveOmit(props, 'class');
</script>

<template>
    <separator
        data-uipkge
        data-slot="separator"
        v-bind="delegatedProps"
        :class="
            cn(
                'shrink-0 bg-border data-[orientation=horizontal]:h-px data-[orientation=horizontal]:w-full data-[orientation=vertical]:h-full data-[orientation=vertical]:w-px',
                props.class,
            )
        "
    />
</template>
