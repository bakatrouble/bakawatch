<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import { type ToggleGroupRootEmits, ToggleGroupRoot, useForwardPropsEmits } from 'reka-ui';
import {
    type HTMLAttributes,
    computed,
    nextTick,
    onBeforeUnmount,
    onMounted,
    provide,
    ref,
    toRef,
    watch,
} from 'vue';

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
        : 'transform 220ms cubic-bezier(0.22, 1, 0.36, 1), width 220ms cubic-bezier(0.22, 1, 0.36, 1), height 220ms cubic-bezier(0.22, 1, 0.36, 1), border-radius 220ms cubic-bezier(0.22, 1, 0.36, 1)';
}

function resetIndicator(): void {
    indicatorStyle.value = { opacity: '0' };
}

function indicatorStyleFor(active: HTMLElement): Record<string, string> {
    return {
        borderRadius: getComputedStyle(active).borderRadius,
        height: `${active.offsetHeight}px`,
        opacity: '1',
        transform: `translate3d(${active.offsetLeft}px, ${active.offsetTop}px, 0)`,
        transition: motionSafeTransition(),
        width: `${active.offsetWidth}px`,
    };
}

function updateIndicator() {
    const root = listEl.value;
    if (!indicatorActive.value || !root) {
        return;
    }
    const active = root.querySelector<HTMLElement>(
        '[data-slot="toggle-group-item"][data-state="on"]',
    );
    if (!active) {
        resetIndicator();
        return;
    }

    // Layout offsets, not getBoundingClientRect: a parent's transform (the dialog's
    // zoom-in) scales the rects, and no ResizeObserver fires when it ends.
    indicatorStyle.value = indicatorStyleFor(active);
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
    if (!root || !indicatorActive.value) {
        return;
    }

    unbindObservers();

    ro = new ResizeObserver(() => updateIndicator());
    ro.observe(root);
    root.querySelectorAll('[data-slot="toggle-group-item"]').forEach((el) => {
        ro!.observe(el);
    });

    mo = new MutationObserver((mutations) => {
        for (const mutation of mutations) {
            if (mutation.type === 'childList') {
                root.querySelectorAll('[data-slot="toggle-group-item"]').forEach((el) => {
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

watch(indicatorActive, (on) => {
    firstPosition = true;
    if (on) {
        void nextTick().then(bindObservers);
    } else {
        unbindObservers();
        indicatorStyle.value = { opacity: '0' };
    }
});

watch(
    () => [props.spacing, props.size, props.variant, props.orientation] as const,
    () => {
        firstPosition = true;
        void nextTick().then(updateIndicator);
    },
);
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
