<script setup lang="ts">
defineOptions({ name: 'UiSwitch' });
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { LoaderCircle } from '@lucide/vue';
import { reactiveOmit } from '@vueuse/core';
import {
    type SwitchRootEmits,
    type SwitchRootProps,
    SwitchRoot,
    SwitchThumb,
    useForwardPropsEmits,
} from 'reka-ui';
import { type HTMLAttributes, computed, getCurrentInstance, useSlots } from 'vue';

const props = defineProps<
    SwitchRootProps & {
        class?: HTMLAttributes['class'];
        size?: 'sm' | 'default' | 'lg';
        checkedChildren?: string;
        unCheckedChildren?: string;
        loading?: boolean;
        color?: 'primary' | 'secondary' | 'success' | 'warning' | 'error' | 'info' | string;
    }
>();

const emits = defineEmits<SwitchRootEmits>();
const slots = useSlots();

const delegatedProps = reactiveOmit(
    props,
    'class',
    'size',
    'modelValue',
    'checkedChildren',
    'unCheckedChildren',
    'loading',
    'color',
);

const forwarded = useForwardPropsEmits(delegatedProps, emits);

// Detect controlled-vs-uncontrolled (Vue auto-defaults Boolean props to `false`,
// so the prop value alone can't distinguish).
const instance = getCurrentInstance();
const isControlled = computed(() => Boolean(instance?.vnode?.props?.['onUpdate:modelValue']));
const userPassedModelValue = computed(() => {
    const raw = instance?.vnode?.props;
    return Boolean(raw && ('modelValue' in raw || 'model-value' in raw));
});

const switchStateBindings = computed(() => {
    if (isControlled.value) {
        return { 'model-value': props.modelValue };
    }
    if (userPassedModelValue.value) {
        return { 'default-value': Boolean(props.modelValue) };
    }
    return { 'default-value': false };
});

const hasChildren = computed(() =>
    Boolean(
        props.checkedChildren ||
        props.unCheckedChildren ||
        slots['checked-children'] ||
        slots['unchecked-children'],
    ),
);

const sizeClasses = computed(() => {
    const height = {
        default: 'h-5',
        lg: 'h-6',
        sm: 'h-4',
    }[props.size ?? 'default'];

    if (hasChildren.value) {
        const width = {
            default: 'min-w-10 w-fit',
            lg: 'min-w-13 w-fit',
            sm: 'min-w-8 w-fit',
        }[props.size ?? 'default'];
        return `${height} ${width}`;
    }

    const width = {
        default: 'w-8',
        lg: 'w-11',
        sm: 'w-6',
    }[props.size ?? 'default'];
    return `${height} ${width}`;
});

const thumbSizes = {
    default: 'size-4',
    lg: 'size-5',
    sm: 'size-3',
};

const thumbTranslate = {
    default: 'data-[state=checked]:translate-x-[calc(100%-2px)]',
    lg: 'data-[state=checked]:translate-x-[calc(100%-5px)]',
    sm: 'data-[state=checked]:translate-x-[calc(100%-2px)]',
};

const textSizes = {
    default: 'text-xs',
    lg: 'text-xs',
    sm: 'text-[0.5rem]',
};

const thumbIconSizes = {
    default: 'size-3',
    lg: 'size-3',
    sm: 'size-2',
};

const colorMap: Record<string, string> = {
    error: 'var(--destructive)',
    info: 'var(--info)',
    primary: 'var(--primary)',
    secondary: 'var(--secondary)',
    success: 'var(--success)',
    warning: 'var(--warning)',
};

const trackStyle = computed(() => ({
    '--switch-checked-bg': props.color ? colorMap[props.color] || props.color : 'var(--primary)',
}));
</script>

<template>
    <switch-root
        v-slot="{ checked }"
        v-bind="{ 'data-slot': 'switch', ...forwarded, ...switchStateBindings }"
        :disabled="props.disabled || props.loading"
        :class="
            cn(
                'peer relative inline-flex shrink-0 items-center overflow-hidden rounded-full border border-transparent shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-(--switch-checked-bg) data-[state=unchecked]:bg-input dark:data-[state=unchecked]:bg-input/80',
                // Track color + light press scale; motion gated for reduced-motion / disabled.
                'enabled:active:scale-0.97 touch-manipulation enabled:active:duration-100 motion-safe:transition-[background-color,border-color,box-shadow,transform,scale] motion-safe:duration-200 motion-safe:ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none',
                sizeClasses,
                props.class,
            )
        "
        :style="trackStyle"
    >
        <!-- Checked children (left side, visible when checked) -->
        <div
            v-if="hasChildren"
            class="pointer-events-none absolute inset-y-0 left-0 flex items-center pl-1 motion-safe:transition-[opacity,transform] motion-safe:duration-200 motion-safe:ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none"
            :class="[
                checked ? 'translate-x-0 opacity-100' : '-translate-x-0.5 opacity-0',
                textSizes[size ?? 'default'],
            ]"
        >
            <span class="truncate font-medium text-primary-foreground">
                <slot name="checked-children">{{ checkedChildren }}</slot>
            </span>
        </div>

        <!-- Unchecked children (right side, visible when unchecked) -->
        <div
            v-if="hasChildren"
            class="pointer-events-none absolute inset-y-0 right-0 flex items-center pr-1 motion-safe:transition-[opacity,transform] motion-safe:duration-200 motion-safe:ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none"
            :class="[
                !checked ? 'translate-x-0 opacity-100' : 'translate-x-0.5 opacity-0',
                textSizes[size ?? 'default'],
            ]"
        >
            <span class="truncate font-medium text-muted-foreground">
                <slot name="unchecked-children">{{ unCheckedChildren }}</slot>
            </span>
        </div>

        <switch-thumb
            data-uipkge
            data-slot="switch-thumb"
            :class="
                cn(
                    // Mild settle (not cartoon bounce) — matches chip/tabs ease family.
                    'pointer-events-none z-10 flex items-center justify-center rounded-full bg-background shadow-sm ring-0 data-[state=unchecked]:translate-x-0 motion-safe:transition-transform motion-safe:duration-200 motion-safe:ease-[cubic-bezier(0.22,1.15,0.36,1)] motion-reduce:transition-none dark:data-[state=checked]:bg-primary-foreground dark:data-[state=unchecked]:bg-foreground',
                    thumbSizes[size ?? 'default'],
                    thumbTranslate[size ?? 'default'],
                )
            "
        >
            <loader-circle
                v-if="loading"
                :class="[
                    thumbIconSizes[size ?? 'default'],
                    'text-muted-foreground motion-safe:animate-spin',
                ]"
            />
            <slot v-else name="thumb" v-bind="{ checked }" />
        </switch-thumb>
    </switch-root>
</template>
