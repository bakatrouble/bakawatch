<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import {
    type HTMLAttributes,
    type VNode,
    Comment,
    Fragment,
    Text,
    computed,
    defineComponent,
    useSlots,
} from 'vue';

export interface AvatarGroupProps {
    class?: HTMLAttributes['class'];
    max?: number;
    overlap?: boolean;
    size?: 'xs' | 'sm' | 'default' | 'lg' | 'xl' | '2xl';
    /** Override the total used for +N when only a subset of avatars is rendered. */
    total?: number;
}

const {
    class: className,
    max: maxProp,
    size: sizeProp = 'default',
    total: totalProp,
    overlap = true,
} = defineProps<AvatarGroupProps>();

const emit = defineEmits<{
    click: [event: MouseEvent];
}>();

function handleClick(event: MouseEvent) {
    emit('click', event);
}

const slots = useSlots();

function isVisibleNode(node: VNode): boolean {
    if (node.type === Comment) {
        return false;
    }
    if (node.type === Text && !String(node.children ?? '').trim()) {
        return false;
    }
    return true;
}

function pushNode(out: VNode[], node: VNode): void {
    if (node.type === Fragment) {
        out.push(...flattenVNodes(node.children as VNode[]));
    } else {
        out.push(node);
    }
}

function flattenVNodes(nodes: VNode[] | undefined): VNode[] {
    const out: VNode[] = [];
    for (const node of nodes ?? []) {
        if (node && isVisibleNode(node)) {
            pushNode(out, node);
        }
    }
    return out;
}

const allChildren = computed(() => flattenVNodes(slots.default?.() as VNode[] | undefined));
const totalCount = computed(() => totalProp ?? allChildren.value.length);
// When overflowing, reserve one slot for the +N chip so max includes the badge.
const isOverflowing = computed(() => maxProp != null && totalCount.value > maxProp);
const visibleLimit = computed(() =>
    isOverflowing.value ? Math.max((maxProp ?? 0) - 1, 0) : allChildren.value.length,
);
const overflowCount = computed(() =>
    isOverflowing.value ? totalCount.value - visibleLimit.value : 0,
);
const visibleChildren = computed(() => allChildren.value.slice(0, visibleLimit.value));

const overflowSizeClass = computed(() => {
    switch (sizeProp) {
        case 'xs': {
            return 'size-4 text-xs';
        }
        case 'sm': {
            return 'size-6 text-xs';
        }
        case 'lg': {
            return 'size-12 text-base';
        }
        case 'xl': {
            return 'size-16 text-lg';
        }
        case '2xl': {
            return 'size-20 text-xl';
        }
        default: {
            return 'size-8 text-sm';
        }
    }
});

// Render pre-flattened VNodes from the default slot.
const VisibleAvatars = defineComponent({
    name: 'AvatarGroupVisible',
    setup() {
        return () => visibleChildren.value;
    },
});
</script>

<template>
    <div
        :class="cn('flex items-center', overlap ? '-space-x-2' : 'gap-1', className)"
        data-uipkge
        data-slot="avatar-group"
        @click="handleClick"
    >
        <visible-avatars />
        <div
            v-if="isOverflowing"
            :class="
                cn(
                    'relative flex shrink-0 overflow-hidden rounded-full bg-muted ring-2 ring-background',
                    overflowSizeClass,
                )
            "
        >
            <slot name="overflow" :count="overflowCount">
                <span class="flex size-full items-center justify-center font-medium">
                    +{{ overflowCount }}
                </span>
            </slot>
        </div>
    </div>
</template>
