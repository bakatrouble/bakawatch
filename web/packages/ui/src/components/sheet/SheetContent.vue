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

import SheetOverlay from './SheetOverlay.vue';

// SFC compiler quirk: when the extension type is a *named* interface
// in an intersection (`DialogContentProps & ExtraProps`), the runtime
// extractor occasionally drops fields from the named interface --
// `side` then warns "accessed during render but not defined on
// instance" every time the FilterSheet mounts. Inlining the literal
// keeps the extractor happy. DialogContentProps stays in the
// intersection so reka-ui's typed props (asChild, trapFocus, etc.)
// flow through useForwardPropsEmits below.
defineOptions({
    inheritAttrs: false,
});

const props = withDefaults(
    defineProps<
        DialogContentProps & {
            class?: HTMLAttributes['class'];
            side?: 'top' | 'right' | 'bottom' | 'left';
        }
    >(),
    { side: 'right' },
);
const emits = defineEmits<{
    escapeKeyDown: [event: KeyboardEvent];
    pointerDownOutside: [event: PointerDownOutsideEvent];
    focusOutside: [event: FocusOutsideEvent];
    interactOutside: [event: PointerDownOutsideEvent | FocusOutsideEvent];
    openAutoFocus: [event: Event];
    closeAutoFocus: [event: Event];
}>();

const delegatedProps = reactiveOmit(props, 'class', 'side');

const forwarded = useForwardPropsEmits(delegatedProps, emits);
</script>

<template>
    <dialog-portal>
        <sheet-overlay />
        <dialog-content
            data-uipkge
            data-slot="sheet-content"
            :class="
                cn(
                    'motion-safe:data-[state=open]:ease-emphasized fixed z-50 flex flex-col gap-4 overflow-hidden frosted shadow-lg transition ease-in-out motion-safe:data-[state=closed]:animate-out motion-safe:data-[state=closed]:duration-200 motion-safe:data-[state=closed]:blur-out-2 motion-safe:data-[state=open]:animate-in motion-safe:data-[state=open]:duration-300 motion-safe:data-[state=open]:blur-in-2',
                    side === 'right' &&
                        'inset-y-0 right-0 h-full w-3/4 border-l motion-safe:data-[state=closed]:slide-out-to-right motion-safe:data-[state=open]:slide-in-from-right sm:max-w-sm',
                    side === 'left' &&
                        'inset-y-0 left-0 h-full w-3/4 border-r motion-safe:data-[state=closed]:slide-out-to-left motion-safe:data-[state=open]:slide-in-from-left sm:max-w-sm',
                    side === 'top' &&
                        'inset-x-0 top-0 h-auto border-b motion-safe:data-[state=closed]:slide-out-to-top motion-safe:data-[state=open]:slide-in-from-top',
                    side === 'bottom' &&
                        'inset-x-0 bottom-0 h-auto border-t motion-safe:data-[state=closed]:slide-out-to-bottom motion-safe:data-[state=open]:slide-in-from-bottom',
                    props.class,
                )
            "
            v-bind="{ ...$attrs, ...forwarded }"
        >
            <slot />

            <dialog-close
                class="absolute top-4 right-4 rounded-sm opacity-70 ring-offset-background transition-opacity hover:opacity-100 focus:ring-2 focus:ring-ring focus:ring-offset-2 focus:outline-hidden disabled:pointer-events-none data-[state=open]:bg-secondary"
            >
                <x class="size-4" aria-hidden="true" />
                <span class="sr-only">Close</span>
            </dialog-close>
        </dialog-content>
    </dialog-portal>
</template>
