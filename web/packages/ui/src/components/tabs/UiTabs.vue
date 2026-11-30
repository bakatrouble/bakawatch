<script setup lang="ts">
defineOptions({ name: 'UiTabs' });
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { reactiveOmit } from '@vueuse/core';
import { type TabsRootEmits, type TabsRootProps, TabsRoot, useForwardPropsEmits } from 'reka-ui';
import { type HTMLAttributes, computed, provide } from 'vue';

const props = defineProps<
    TabsRootProps & {
        class?: HTMLAttributes['class'];
        orientation?: 'horizontal' | 'vertical';
    }
>();
const emits = defineEmits<TabsRootEmits>();

const delegatedProps = reactiveOmit(props, 'class', 'orientation');
const forwarded = useForwardPropsEmits(delegatedProps, emits);

// Make orientation reachable from descendants without each consumer having to
// pass it manually. TabsList / TabsTrigger inject this to apply variant CSS.
provide(
    Symbol.for('tabsOrientation'),
    computed(() => props.orientation ?? 'horizontal'),
);
</script>

<template>
    <tabs-root
        data-uipkge
        data-slot="tabs"
        :data-orientation="orientation ?? 'horizontal'"
        :orientation="orientation ?? 'horizontal'"
        v-bind="forwarded"
        :class="
            cn(
                'flex w-full',
                orientation === 'vertical' ? 'flex-row gap-4' : 'flex-col gap-2',
                props.class,
            )
        "
    >
        <slot />
    </tabs-root>
</template>
