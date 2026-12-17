<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import { TabsList, useForwardProps } from 'reka-ui';
import { type HTMLAttributes, computed, inject } from 'vue';

import { useSlidingIndicator } from '../../composables/useSlidingIndicator.ts';
import { tabsListVariants } from './tabs.variants.ts';

// Inlined unions: SFC compiler can't extract runtime props from
// indexed-access types or reka-ui's TabsListProps.
const props = withDefaults(
    defineProps<{
        class?: HTMLAttributes['class'];
        variant?: 'segmented' | 'pill' | 'underline';
        orientation?: 'horizontal' | 'vertical';
        asChild?: boolean;
        as?: string | object;
        loop?: boolean;
        /** Enable sliding active indicator (default true). When false, active surface paints on the trigger. */
        animated?: boolean;
    }>(),
    {
        animated: true,
    },
);

const delegatedProps = reactiveOmit(props, 'class', 'variant', 'orientation', 'animated');
const forwarded = useForwardProps(delegatedProps);

// Inherit orientation from <Tabs> when not set explicitly. Provided as a
// computed ref by Tabs.vue so updates propagate.
const tabsOrientation = inject<{ value: 'horizontal' | 'vertical' } | 'horizontal' | 'vertical'>(
    Symbol.for('tabsOrientation'),
    'horizontal',
);
const effectiveOrientation = computed(() => {
    if (props.orientation) {
        return props.orientation;
    }
    return typeof tabsOrientation === 'string' ? tabsOrientation : tabsOrientation.value;
});

const variant = computed(() => props.variant ?? 'segmented');

function underlineStyle(
    active: HTMLElement,
    root: HTMLElement,
    geometry: { left: number; top: number; transition: string },
): Record<string, string> {
    const thickness = 2;
    const { left, top, transition } = geometry;
    return effectiveOrientation.value === 'vertical'
        ? {
              height: `${active.offsetHeight}px`,
              opacity: '1',
              transform: `translate3d(${root.clientWidth - thickness}px, ${top}px, 0)`,
              transition,
              width: `${thickness}px`,
          }
        : {
              height: `${thickness}px`,
              opacity: '1',
              transform: `translate3d(${left}px, ${root.clientHeight - thickness}px, 0)`,
              transition,
              width: `${active.offsetWidth}px`,
          };
}

function indicatorStyleFor(
    active: HTMLElement,
    root: HTMLElement,
    transition: string,
): Record<string, string> {
    const left = active.offsetLeft;
    const top = active.offsetTop;
    if (variant.value === 'underline') {
        return underlineStyle(active, root, { left, top, transition });
    }
    return {
        height: `${active.offsetHeight}px`,
        opacity: '1',
        transform: `translate3d(${left}px, ${top}px, 0)`,
        transition,
        width: `${active.offsetWidth}px`,
    };
}

const { indicatorStyle, setListRef } = useSlidingIndicator({
    activeState: 'active',
    enabled: () => props.animated,
    measure: indicatorStyleFor,
    resetOn: () => [variant.value, effectiveOrientation.value],
    transition:
        'transform 220ms cubic-bezier(0.22, 1, 0.36, 1), width 220ms cubic-bezier(0.22, 1, 0.36, 1), height 220ms cubic-bezier(0.22, 1, 0.36, 1)',
    triggerSlot: 'tabs-trigger',
});

const indicatorClass = computed(() => {
    if (variant.value === 'pill') {
        return 'pointer-events-none absolute top-0 left-0 z-0 rounded-full bg-primary shadow-xs will-change-transform';
    }
    if (variant.value === 'underline') {
        return 'pointer-events-none absolute top-0 left-0 z-0 bg-foreground will-change-transform';
    }
    // segmented
    return 'pointer-events-none absolute top-0 left-0 z-0 rounded-sm bg-primary shadow-xs will-change-transform';
});
</script>

<template>
    <tabs-list
        :ref="setListRef"
        data-uipkge
        data-slot="tabs-list"
        :data-animated="animated ? 'true' : 'false'"
        v-bind="forwarded"
        :class="
            cn(
                'group/list relative',
                tabsListVariants({ variant, orientation: effectiveOrientation }),
                props.class,
            )
        "
    >
        <span
            v-if="animated"
            data-slot="tabs-indicator"
            aria-hidden="true"
            :class="indicatorClass"
            :style="indicatorStyle"
        />
        <slot />
    </tabs-list>
</template>
