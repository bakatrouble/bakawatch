<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import {
    type FocusOutsideEvent,
    type PointerDownOutsideEvent,
    type PopoverContentProps,
    PopoverContent,
    PopoverPortal,
    useForwardPropsEmits,
} from 'reka-ui';
import { type HTMLAttributes, inject } from 'vue';

import { POPOVER_INJECTION_KEY } from './context';

defineOptions({
    inheritAttrs: false,
});

const props = withDefaults(
    defineProps<
        PopoverContentProps & { class?: HTMLAttributes['class'] } & {
            to?: string | HTMLElement;
        }
    >(),
    {
        align: 'center',
        sideOffset: 4,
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

const ctx = inject(POPOVER_INJECTION_KEY, null);

const delegatedProps = reactiveOmit(props, 'class');

const forwarded = useForwardPropsEmits(delegatedProps, emits);

// Compose so closeBehavior still applies when consumers pass their own handlers.
// Spread after `forwarded` so we replace (not merge-double) the emit wrappers.
function onPointerDownOutside(e: Event) {
    const mode = ctx?.closeBehavior.value ?? 'auto';
    if (mode === 'esc' || mode === 'manual' || mode === 'none') {
        e.preventDefault();
    }
    emits('pointerDownOutside', e as never);
}

function onEscapeKeyDown(e: KeyboardEvent) {
    const mode = ctx?.closeBehavior.value ?? 'auto';
    if (mode === 'click-outside' || mode === 'manual' || mode === 'none') {
        e.preventDefault();
    }
    emits('escapeKeyDown', e);
}
</script>

<template>
    <popover-portal :to="props.to">
        <popover-content
            data-uipkge
            data-slot="popover-content"
            v-bind="{
                ...$attrs,
                ...forwarded,
                onPointerDownOutside,
                onEscapeKeyDown,
            }"
            :class="
                cn(
                    'motion-safe:data-[state=open]:ease-emphasized z-50 w-72 origin-(--reka-popover-content-transform-origin) rounded-md border frosted p-4 text-popover-foreground shadow-md outline-hidden motion-safe:data-[side=bottom]:slide-in-from-top-2 motion-safe:data-[side=left]:slide-in-from-right-2 motion-safe:data-[side=right]:slide-in-from-left-2 motion-safe:data-[side=top]:slide-in-from-bottom-2 motion-safe:data-[state=closed]:animate-out motion-safe:data-[state=closed]:duration-(--dur-exit) motion-safe:data-[state=closed]:fade-out-0 motion-safe:data-[state=closed]:zoom-out-95 motion-safe:data-[state=closed]:blur-out-2 motion-safe:data-[state=open]:animate-in motion-safe:data-[state=open]:duration-200 motion-safe:data-[state=open]:fade-in-0 motion-safe:data-[state=open]:zoom-in-95 motion-safe:data-[state=open]:blur-in-2',
                    props.class,
                )
            "
        >
            <slot />
        </popover-content>
    </popover-portal>
</template>
