<script setup lang="ts">
    // Stage placeholder while the current item has no playable source: the item name,
    // a spinner and a short state text while the item is still on its way.
    import { LoaderCircleIcon } from '@lucide/vue';
    import { computed } from 'vue';
    import { stageWait } from '../../utils/stageWait';

    const props = defineProps<{
        name: string;
        item: {
            ingestStatus: string;
            sourceUrl: string;
            playableUrl: string;
        } | null;
    }>();

    const wait = computed(() => stageWait(props.item));
</script>

<template>
    <div class="room-stage-empty">
        <div class="flex flex-col items-center gap-2">
            <loader-circle-icon
                v-if="wait.spinner"
                class="size-6 animate-spin motion-reduce:animate-none"
                aria-hidden="true"
            />
            <p class="break-all">{{ props.name }}</p>
            <p v-if="wait.text !== null" class="text-xs">{{ wait.text }}</p>
        </div>
    </div>
</template>
