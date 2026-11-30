<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { X } from '@lucide/vue';
import { reactiveOmit } from '@vueuse/core';
import {
    type DialogContentProps,
    type FocusOutsideEvent,
    type PointerDownOutsideEvent,
    DialogClose,
    DialogContent,
    DialogPortal,
    useForwardPropsEmits,
} from 'reka-ui';
import type { HTMLAttributes } from 'vue';

import DialogOverlay from './DialogOverlay.vue';

defineOptions({
    inheritAttrs: false,
});

const props = withDefaults(
    defineProps<
        DialogContentProps & { class?: HTMLAttributes['class']; showCloseButton?: boolean } & {
            to?: string | HTMLElement;
        }
    >(),
    {
        showCloseButton: true,
    },
);
const emits = defineEmits<{
    escapeKeyDown: [event: KeyboardEvent];
    pointerDownOutside: [event: PointerDownOutsideEvent];
    focusOutside: [event: FocusOutsideEvent];
    interactOutside: [event: PointerDownOutsideEvent | FocusOutsideEvent];
    openAutoFocus: [event: Event];
    closeAutoFocus: [event: Event];
}>();

const delegatedProps = reactiveOmit(props, 'class');

const forwarded = useForwardPropsEmits(delegatedProps, emits);
</script>

<template>
    <dialog-portal :to="props.to">
        <dialog-overlay />
        <dialog-content
            data-uipkge
            data-slot="dialog-content"
            role="dialog"
            v-bind="{ ...$attrs, ...forwarded }"
            :class="
                cn(
                    'data-[state=open]:ease-emphasized fixed top-[50%] left-[50%] z-50 grid w-full max-w-[calc(100%-2rem)] translate-[-50%] gap-4 rounded-lg border frosted p-6 shadow-lg duration-200 data-[state=closed]:animate-out data-[state=closed]:duration-(--dur-exit) data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 data-[state=closed]:blur-out-2 data-[state=open]:animate-in data-[state=open]:duration-200 data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=open]:blur-in-2 sm:max-w-lg',
                    props.class,
                )
            "
        >
            <slot />

            <dialog-close
                v-if="showCloseButton"
                data-uipkge
                data-slot="dialog-close"
                data-testid="dialog-close"
                class="absolute top-4 right-4 rounded-sm opacity-70 ring-offset-background transition-opacity hover:opacity-100 focus:ring-2 focus:ring-ring focus:ring-offset-2 focus:outline-hidden disabled:pointer-events-none data-[state=open]:bg-accent data-[state=open]:text-muted-foreground [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*=size-])]:size-4"
            >
                <x aria-hidden="true" />
                <span class="sr-only">Close</span>
            </dialog-close>
        </dialog-content>
    </dialog-portal>
</template>
