<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import type { DialogOverlayProps } from 'reka-ui';
import { DialogOverlay } from 'reka-ui';
import type { HTMLAttributes } from 'vue';

const props = defineProps<DialogOverlayProps & { class?: HTMLAttributes['class'] }>();

const delegatedProps = reactiveOmit(props, 'class');
</script>

<template>
    <dialog-overlay
        data-uipkge
        data-slot="dialog-overlay"
        v-bind="delegatedProps"
        :class="
            cn(
                'data-[state=open]:animate-in',
                'data-[state=closed]:animate-out',
                'data-[state=open]:ease-emphasized',
                'data-[state=open]:blur-in-2',
                'data-[state=closed]:blur-out-2',
                'data-[state=closed]:fade-out-0',
                'data-[state=open]:fade-in-0',
                'bg-background/70',
                'backdrop-blur-md',
                'fixed',
                'inset-0',
                'z-50',
                'data-[state=closed]:duration-(--dur-exit)',
                'data-[state=open]:duration-200',
                props.class,
            )
        "
    >
        <slot />
    </dialog-overlay>
</template>
