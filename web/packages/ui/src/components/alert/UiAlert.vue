<script setup lang="ts">
defineOptions({ name: 'UiAlert' });
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { CircleAlert, CircleCheck, Info, TriangleAlert } from '@lucide/vue';
import type { HTMLAttributes } from 'vue';

import { alertVariants } from './alert.variants.ts';

// Inlined union: SFC compiler can't extract runtime props from
// `AlertVariants['variant']`.
const props = defineProps<{
    class?: HTMLAttributes['class'];
    variant?: 'default' | 'destructive';
    icon?: 'info' | 'warning' | 'error' | 'success';
    title?: string;
    text?: string;
}>();
</script>

<template>
    <div
        role="alert"
        data-uipkge
        data-slot="alert"
        :class="cn(alertVariants({ variant }), props.class)"
    >
        <!--
      Icons and composition children must be direct root descendants so the
      `[&>svg]` absolute layout in alertVariants can position and pad correctly.
    -->
        <circle-alert v-if="icon === 'error'" class="size-4" aria-hidden="true" />
        <circle-check v-else-if="icon === 'success'" class="size-4" aria-hidden="true" />
        <triangle-alert v-else-if="icon === 'warning'" class="size-4" aria-hidden="true" />
        <info v-else-if="icon === 'info'" class="size-4" aria-hidden="true" />

        <p
            v-if="title"
            data-uipkge
            data-slot="alert-title"
            class="mb-1 text-sm leading-none font-medium tracking-tight"
        >
            {{ title }}
        </p>
        <div
            v-if="text"
            data-uipkge
            data-slot="alert-description"
            class="text-sm leading-relaxed text-muted-foreground [&_p]:leading-relaxed"
        >
            {{ text }}
        </div>
        <slot />
    </div>
</template>
