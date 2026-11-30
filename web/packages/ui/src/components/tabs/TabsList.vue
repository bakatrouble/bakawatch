<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import { TabsList, useForwardProps } from 'reka-ui';
import {
    type HTMLAttributes,
    computed,
    inject,
    nextTick,
    onBeforeUnmount,
    onMounted,
    ref,
    watch,
} from 'vue';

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

const listEl = ref<HTMLElement | null>(null);
const indicatorStyle = ref<Record<string, string>>({
    opacity: '0',
});
let ro: ResizeObserver | null = null;
let mo: MutationObserver | null = null;
let firstPosition = true;

function resolveListEl(node: unknown): HTMLElement | null {
    if (!node) {
        return null;
    }
    if (node instanceof HTMLElement) {
        return node;
    }
    // reka-ui may expose a component instance with $el
    const el = (node as { $el?: unknown }).$el;
    return el instanceof HTMLElement ? el : null;
}

function setListRef(node: unknown) {
    listEl.value = resolveListEl(node);
}

function motionSafeTransition() {
    if (
        typeof window !== 'undefined' &&
        window.matchMedia('(prefers-reduced-motion: reduce)').matches
    ) {
        return 'none';
    }
    return firstPosition
        ? 'none'
        : 'transform 220ms cubic-bezier(0.22, 1, 0.36, 1), width 220ms cubic-bezier(0.22, 1, 0.36, 1), height 220ms cubic-bezier(0.22, 1, 0.36, 1)';
}

function activeTrigger(root: HTMLElement): HTMLElement | null {
    return root.querySelector<HTMLElement>('[data-slot="tabs-trigger"][data-state="active"]');
}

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

function updateIndicator() {
    const root = props.animated ? listEl.value : null;
    if (!root) {
        return;
    }
    const active = activeTrigger(root);
    if (!active) {
        indicatorStyle.value = { opacity: '0' };
        return;
    }

    // Layout offsets, not getBoundingClientRect: rects include ancestor transforms (a dialog's
    // zoom-in), and no observer re-measures after that animation, so the highlight would stay off.
    // The triggers' offsetParent is the list (position: relative).
    indicatorStyle.value = indicatorStyleFor(active, root, motionSafeTransition());
    firstPosition = false;
}

function unbindObservers() {
    ro?.disconnect();
    mo?.disconnect();
    ro = null;
    mo = null;
}

function bindObservers() {
    const root = listEl.value;
    if (!root || !props.animated) {
        return;
    }

    unbindObservers();

    ro = new ResizeObserver(() => updateIndicator());
    ro.observe(root);
    root.querySelectorAll('[data-slot="tabs-trigger"]').forEach((el) => {
        ro!.observe(el);
    });

    mo = new MutationObserver((mutations) => {
        // Re-observe new triggers without treating parent re-renders as first paint.
        for (const mutation of mutations) {
            if (mutation.type === 'childList') {
                root.querySelectorAll('[data-slot="tabs-trigger"]').forEach((el) => {
                    ro?.observe(el);
                });
            }
        }
        void nextTick().then(updateIndicator);
    });
    mo.observe(root, {
        attributeFilter: ['data-state'],
        attributes: true,
        childList: true,
        subtree: true,
    });

    updateIndicator();
}

onMounted(() => {
    void nextTick().then(() => {
        // reka-ui component ref may resolve a tick later
        if (!listEl.value) {
            requestAnimationFrame(() => bindObservers());
        } else {
            bindObservers();
        }
    });
});

onBeforeUnmount(() => {
    unbindObservers();
});

watch(
    () => [variant.value, effectiveOrientation.value] as const,
    () => {
        firstPosition = true;
        void nextTick().then(updateIndicator);
    },
);

watch(
    () => props.animated,
    (on) => {
        firstPosition = true;
        if (on) {
            void nextTick().then(bindObservers);
        } else {
            unbindObservers();
            indicatorStyle.value = { opacity: '0' };
        }
    },
);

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
