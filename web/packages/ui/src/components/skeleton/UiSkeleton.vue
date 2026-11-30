<script setup lang="ts">
defineOptions({ name: 'UiSkeleton' });
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { type HTMLAttributes, computed } from 'vue';

interface Props {
    class?: HTMLAttributes['class'];
    variant?:
        | 'rectangular'
        | 'rounded'
        | 'circular'
        | 'text'
        | 'avatar'
        | 'image'
        | 'card'
        | 'table-row';
    width?: string;
    height?: string;
    loading?: boolean;
}

const {
    class: className,
    height: heightProp,
    width: widthProp,
    loading = true,
    variant = 'rectangular',
} = defineProps<Props>();

const variantClasses = {
    avatar: 'rounded-full size-10',
    card: 'rounded-xl size-full min-h-30',
    circular: 'rounded-full',
    image: 'rounded-lg size-24',
    rectangular: '',
    rounded: 'rounded-md',
    'table-row': 'rounded h-10 w-full',
    text: 'rounded h-4 w-full',
};

const variantStyles = computed(() => {
    const base: Record<string, string> = {};
    if (widthProp) {
        base.width = widthProp;
    }
    if (heightProp) {
        base.height = heightProp;
    }
    return Object.keys(base).length > 0 ? base : undefined;
});
</script>

<template>
    <div
        v-if="loading"
        data-uipkge
        data-slot="skeleton"
        aria-hidden="true"
        :class="cn('skeleton-shimmer', variantClasses[variant || 'rectangular'], className)"
        :style="variantStyles"
    />
    <slot v-else />
</template>

<style scoped>
/* Slow left-to-right gradient sweep. Per NN/g, slow shimmer reads as
   faster loading than a pulse. 1.8s loop is the documented sweet spot. */
.skeleton-shimmer {
    background: linear-gradient(
        90deg,
        color-mix(in srgb, var(--muted) 100%, transparent) 0%,
        color-mix(in srgb, var(--muted) 60%, var(--foreground) 8%) 50%,
        color-mix(in srgb, var(--muted) 100%, transparent) 100%
    );
    background-size: 200% 100%;
    animation: skeleton-shimmer 1.8s linear infinite;
}
@keyframes skeleton-shimmer {
    from {
        background-position: 200% 0;
    }
    to {
        background-position: -200% 0;
    }
}
@media (prefers-reduced-motion: reduce) {
    .skeleton-shimmer {
        animation: none;
        background: var(--muted);
    }
}
</style>
