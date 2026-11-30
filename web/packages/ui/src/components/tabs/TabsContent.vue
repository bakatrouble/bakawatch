<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { injectTabsRootContext, TabsContent } from 'reka-ui';
import type { HTMLAttributes } from 'vue';
import { ref, watch } from 'vue';

interface Props {
    class?: HTMLAttributes['class'];
    value: string;
    forceMount?: boolean;
}

const props = defineProps<Props>();

// The panel slides in from the side the switch comes from, worked out here from the
// tab order: a later tab from the right, an earlier one from the left.
const rootContext = injectTabsRootContext();
const side = ref<'left' | 'right'>('right');

watch(rootContext.modelValue, (next, prev) => {
    if (next !== props.value) return;
    const order = Array.from(rootContext.contentIds.value);
    const from = order.indexOf(prev as string);
    const to = order.indexOf(next);
    side.value = from === -1 || to >= from ? 'right' : 'left';
});

// While the slide runs the panel cannot scroll: its overflow is hidden until the
// animation ends. Only the panel's own animation counts, not one inside it.
function setAnimating(event: AnimationEvent): void {
    const panel = event.currentTarget;
    if (event.target !== panel || !(panel instanceof HTMLElement)) return;
    panel.dataset.animating = event.type === 'animationstart' ? 'true' : '';
}

const slideClass: Record<'left' | 'right', string> = {
    right: 'motion-safe:data-[state=active]:[animation:tab-content-slide-from-right_220ms_cubic-bezier(0.22,1,0.36,1)]',
    left: 'motion-safe:data-[state=active]:[animation:tab-content-slide-from-left_220ms_cubic-bezier(0.22,1,0.36,1)]',
};
</script>

<template>
    <tabs-content
        v-slot="slotProps"
        :value="props.value"
        :force-mount="props.forceMount"
        :class="
            cn(
                'flex-1 ring-offset-background focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-[3px] focus-visible:ring-ring/50 focus-visible:outline-none data-[state=inactive]:hidden',
                slideClass[side],
                props.class,
            )
        "
        data-uipkge
        data-slot="tabs-content"
        @animationstart="setAnimating"
        @animationend="setAnimating"
        @animationcancel="setAnimating"
    >
        <slot v-bind="slotProps" />
    </tabs-content>
</template>

<style>
/* Non-scoped on purpose: the arbitrary animation utilities above name these keyframes. */
[data-slot='tabs-content'][data-animating='true'] {
    overflow: hidden !important;
}

@keyframes tab-content-slide-from-right {
    from {
        transform: translateX(1.5rem);
        opacity: 0;
    }
    to {
        transform: none;
        opacity: 1;
    }
}

@keyframes tab-content-slide-from-left {
    from {
        transform: translateX(-1.5rem);
        opacity: 0;
    }
    to {
        transform: none;
        opacity: 1;
    }
}

/* Clip sideways overflow at all times, so the slide's offset never shows a horizontal scrollbar. */
[data-slot='tabs-content'] {
    overflow-x: clip;
}
</style>
