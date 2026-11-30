<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import type { DialogDescriptionProps } from 'reka-ui';
import { DialogDescription } from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const props = defineProps<DialogDescriptionProps & { class?: HTMLAttributes['class'] }>();

const delegatedProps = reactiveOmit(props, 'class');
</script>

<template>
    <dialog-description
        data-uipkge
        data-slot="sheet-description"
        :class="cn('text-sm text-muted-foreground', props.class)"
        v-bind="delegatedProps"
    >
        <slot />
    </dialog-description>
</template>
