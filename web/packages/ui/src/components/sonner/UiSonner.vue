<script lang="ts" setup>
defineOptions({ name: 'UiSonner' });
import { cn } from '@bakawatch/shared/lib/utils.ts';
import { CircleCheck, Info, LoaderCircle, OctagonX, TriangleAlert, X } from '@lucide/vue';
import { type ToasterProps, Toaster as Sonner } from 'vue-sonner';

// Sonner cadence — UX_MICROINTERACTIONS.md research:
// 4000ms default, bottom-right position so swipe-right dismiss reads
// naturally, max 3 visible (older stack with scale offset), rich colors
// so success/error/info/warning each get distinct variants.
const { class: className } = withDefaults(defineProps<ToasterProps>(), {
    closeButton: false,
    duration: 4000,
    expand: false,
    position: 'bottom-right',
    richColors: true,
    visibleToasts: 3,
});
</script>

<template>
    <sonner
        :class="cn('toaster group', className)"
        :style="{
            '--normal-bg': 'var(--popover)',
            '--normal-text': 'var(--popover-foreground)',
            '--normal-border': 'var(--border)',
            '--border-radius': 'var(--radius)',
        }"
        v-bind="$props"
    >
        <template #success-icon>
            <circle-check class="size-4" aria-hidden="true" />
        </template>
        <template #info-icon>
            <info class="size-4" aria-hidden="true" />
        </template>
        <template #warning-icon>
            <triangle-alert class="size-4" aria-hidden="true" />
        </template>
        <template #error-icon>
            <octagon-x class="size-4" aria-hidden="true" />
        </template>
        <template #loading-icon>
            <div>
                <loader-circle class="size-4 motion-safe:animate-spin" aria-hidden="true" />
            </div>
        </template>
        <template #close-icon>
            <x class="size-4" aria-hidden="true" />
        </template>
    </sonner>
</template>
