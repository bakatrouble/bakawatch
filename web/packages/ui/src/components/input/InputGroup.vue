<script setup lang="ts">
import { cn } from '@bakawatch/shared/lib/utils.ts';
import type { HTMLAttributes } from 'vue';

interface Props {
    class?: HTMLAttributes['class'];
    size?: 'small' | 'middle' | 'large';
    disabled?: boolean;
}

const { class: className, size = 'middle' } = defineProps<Props>();

const sizeClasses: Record<string, string> = {
    large: 'h-11 text-base',
    middle: 'h-9 text-sm',
    small: 'h-8 text-xs',
};
</script>

<template>
    <div
        data-uipkge
        data-slot="input-group"
        :data-size="size"
        :data-disabled="disabled ? '' : undefined"
        :class="
            cn(
                'group/input-group relative flex w-full items-stretch rounded-md border border-input bg-background shadow-xs transition-[color,box-shadow]',
                'focus-within:border-ring focus-within:ring-[3px] focus-within:ring-ring/50 focus-within:outline-none',
                '**:data-[slot=input]:rounded-none **:data-[slot=input]:border-0 **:data-[slot=input]:bg-transparent **:data-[slot=input]:shadow-none **:data-[slot=input]:focus-within:ring-0',
                '[&_input]:h-full [&_input]:flex-1 [&_input]:border-0 [&_input]:bg-transparent [&_input]:px-3 [&_input]:text-sm [&_input]:outline-none [&_input]:focus-visible:ring-0',
                disabled && 'pointer-events-none cursor-not-allowed bg-muted/30 opacity-50',
                sizeClasses[size],
                className,
            )
        "
    >
        <slot />
    </div>
</template>
