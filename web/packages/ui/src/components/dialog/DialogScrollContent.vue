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
    DialogOverlay,
    DialogPortal,
    useForwardPropsEmits,
} from 'reka-ui';
import type { HTMLAttributes } from 'vue';

defineOptions({
    inheritAttrs: false,
});

const props = defineProps<DialogContentProps & { class?: HTMLAttributes['class'] }>();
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
    <dialog-portal>
        <dialog-overlay
            class="data-[state=open]:ease-emphasized fixed inset-0 z-50 grid place-items-center overflow-y-auto bg-foreground/50 data-[state=closed]:animate-out data-[state=closed]:duration-(--dur-exit) data-[state=closed]:fade-out-0 data-[state=closed]:blur-out-2 data-[state=open]:animate-in data-[state=open]:duration-200 data-[state=open]:fade-in-0 data-[state=open]:blur-in-2"
        >
            <dialog-content
                data-uipkge
                data-slot="dialog-content"
                role="dialog"
                :class="
                    cn(
                        'relative z-50 my-8 grid w-full max-w-lg gap-4 border frosted p-6 shadow-lg duration-200 sm:rounded-lg md:w-full',
                        props.class,
                    )
                "
                v-bind="{ ...$attrs, ...forwarded }"
                @pointer-down-outside="
                    (event) => {
                        const originalEvent = event.detail.originalEvent;
                        const target = originalEvent.target as HTMLElement;
                        if (
                            originalEvent.offsetX > target.clientWidth ||
                            originalEvent.offsetY > target.clientHeight
                        ) {
                            event.preventDefault();
                        }
                    }
                "
            >
                <slot />

                <dialog-close
                    data-uipkge
                    data-slot="dialog-close"
                    class="absolute top-4 right-4 rounded-md p-0.5 transition-colors duration-200 hover:bg-secondary"
                >
                    <x class="size-4" aria-hidden="true" />
                    <span class="sr-only">Close</span>
                </dialog-close>
            </dialog-content>
        </dialog-overlay>
    </dialog-portal>
</template>
