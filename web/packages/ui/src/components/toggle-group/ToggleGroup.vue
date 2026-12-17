<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import { type ToggleGroupRootEmits, ToggleGroupRoot, useForwardPropsEmits } from 'reka-ui';
import { type HTMLAttributes, computed, provide, toRef } from 'vue';

import { useSlidingIndicator } from '../../composables/useSlidingIndicator.ts';

// Inlined unions: SFC compiler can't extract runtime props from
// `VariantProps<typeof toggleVariants>['...']`. Same for the
// reka-ui `ToggleGroupRootProps` (no exports.types). Inline the
// surface we expose.
const props = withDefaults(
    defineProps<{
        class?: HTMLAttributes['class'];
        variant?: 'default' | 'outline';
        size?: 'default' | 'sm' | 'lg';
        spacing?: number;
        asChild?: boolean;
        as?: string | object;
        type?: 'single' | 'multiple';
        modelValue?: string | string[];
        defaultValue?: string | string[];
        disabled?: boolean;
        loop?: boolean;
        orientation?: 'horizontal' | 'vertical';
        rovingFocus?: boolean;
        dir?: 'ltr' | 'rtl';
        /** Sliding selection indicator for single-select (default true). Multi-select keeps item chrome. */
        animated?: boolean;
    }>(),
    {
        animated: true,
        spacing: 0,
    },
);

const emits = defineEmits<ToggleGroupRootEmits>();

// Provide reactive refs so items pick up live variant/size/spacing changes.
provide('toggleGroup', {
    size: toRef(props, 'size'),
    spacing: toRef(props, 'spacing'),
    variant: toRef(props, 'variant'),
});

const delegatedProps = reactiveOmit(props, 'class', 'size', 'variant', 'animated');
const forwarded = useForwardPropsEmits(delegatedProps, emits);

// Sliding pill only for single-select. Multi-select paints per-item surfaces.
const indicatorActive = computed(() => props.animated !== false && props.type !== 'multiple');

function indicatorStyleFor(active: HTMLElement, transition: string): Record<string, string> {
    return {
        borderRadius: getComputedStyle(active).borderRadius,
        height: `${active.offsetHeight}px`,
        opacity: '1',
        transform: `translate3d(${active.offsetLeft}px, ${active.offsetTop}px, 0)`,
        transition,
        width: `${active.offsetWidth}px`,
    };
}

const { indicatorStyle, setListRef } = useSlidingIndicator({
    activeState: 'on',
    enabled: () => indicatorActive.value,
    measure: (active, _root, transition) => indicatorStyleFor(active, transition),
    resetOn: () => [props.spacing, props.size, props.variant, props.orientation],
    transition:
        'transform 220ms cubic-bezier(0.22, 1, 0.36, 1), width 220ms cubic-bezier(0.22, 1, 0.36, 1), height 220ms cubic-bezier(0.22, 1, 0.36, 1), border-radius 220ms cubic-bezier(0.22, 1, 0.36, 1)',
    triggerSlot: 'toggle-group-item',
});
</script>

<template>
    <toggle-group-root
        :ref="setListRef"
        v-slot="slotProps"
        data-uipkge
        data-slot="toggle-group"
        :data-size="size"
        :data-variant="variant"
        :data-spacing="spacing"
        :data-animated="indicatorActive ? 'true' : 'false'"
        :style="{
            '--gap': spacing,
        }"
        v-bind="forwarded"
        :class="
            cn(
                'group/toggle-group relative flex w-fit items-center gap-[--spacing(var(--gap))] rounded-md data-[spacing=default]:data-[variant=outline]:shadow-xs',
                props.class,
            )
        "
    >
        <span
            v-if="indicatorActive"
            data-slot="toggle-group-indicator"
            aria-hidden="true"
            class="pointer-events-none absolute top-0 left-0 z-0 bg-accent shadow-xs will-change-transform"
            :style="indicatorStyle"
        />
        <slot v-bind="slotProps" />
    </toggle-group-root>
</template>
