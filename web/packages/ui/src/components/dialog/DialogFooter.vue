<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { DialogClose } from 'reka-ui';
import type { HTMLAttributes } from 'vue';
import { Button } from '../button';

const props = withDefaults(
    defineProps<{
        class?: HTMLAttributes['class'];
        showCloseButton?: boolean;
    }>(),
    {
        showCloseButton: false,
    },
);
</script>

<template>
    <div
        data-uipkge
        data-slot="dialog-footer"
        :class="cn('flex flex-col-reverse gap-2 sm:flex-row sm:justify-end', props.class)"
    >
        <slot />
        <dialog-close v-if="showCloseButton" as-child>
            <button type="button" variant="outline">Close</button>
        </dialog-close>
    </div>
</template>
