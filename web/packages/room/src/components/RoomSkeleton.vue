<script setup lang="ts">
// Placeholder of the room page until the first snapshot: the header bar, the stage
// and the sidebar, drawn in the places the real ones take, so nothing moves when
// the snapshot lands. The sidebar shows from the desktop breakpoint up, like the
// real one; below it the bottom sheet or side panel is closed while loading.
import { UiSkeleton } from '@bakawatch/ui/components/skeleton/index.ts';
</script>

<template>
    <div
        class="flex min-h-0 flex-1 flex-col gap-2"
        role="status"
        aria-label="Loading room"
        data-testid="room-loading-skeleton"
        aria-busy="true"
    >
        <div class="flex shrink-0 flex-wrap items-center gap-2" aria-hidden="true">
            <ui-skeleton variant="rounded" class="h-5 w-20 motion-reduce:animate-none" />
            <ui-skeleton variant="rounded" class="h-5 w-40 motion-reduce:animate-none" />
            <ui-skeleton variant="rounded" class="size-7 motion-reduce:animate-none" />
            <ui-skeleton variant="rounded" class="ml-auto h-6 w-24 motion-reduce:animate-none" />
        </div>
        <div class="room-layout" aria-hidden="true">
            <div class="room-track">
                <div class="room-main">
                    <section class="room-stage">
                        <ui-skeleton
                            variant="rounded"
                            class="size-full rounded-none motion-reduce:animate-none"
                        />
                    </section>
                </div>
                <div
                    class="ml-3 hidden w-88 shrink-0 flex-col gap-2 rounded-xl border border-border frosted p-3 lg:flex"
                >
                    <ui-skeleton variant="rounded" class="h-8 w-40 motion-reduce:animate-none" />
                    <ui-skeleton
                        v-for="row in 4"
                        :key="row"
                        variant="rounded"
                        class="h-12 w-full motion-reduce:animate-none"
                    />
                    <ui-skeleton
                        variant="rounded"
                        class="mt-auto h-8 w-full motion-reduce:animate-none"
                    />
                </div>
            </div>
        </div>
    </div>
</template>
