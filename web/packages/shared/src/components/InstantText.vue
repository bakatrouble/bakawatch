<script setup lang="ts">
// An instant from the server, shown in the viewer's local time. The text follows
// the value, so the display updates with it. A null value shows `empty`.
import { computed } from 'vue';
import { formatInstantClock, formatInstantDate, formatInstantLocal } from '../utils/instant.ts';

const props = withDefaults(
    defineProps<{
        value: string | null;
        kind?: 'date' | 'local' | 'clock';
        empty?: string;
    }>(),
    { kind: 'local', empty: '' },
);

const text = computed<string>(() => {
    if (props.value === null) {
        return props.empty;
    }
    switch (props.kind) {
        case 'date':
            return formatInstantDate(props.value);
        case 'clock':
            return formatInstantClock(props.value);
        default:
            return formatInstantLocal(props.value);
    }
});
</script>

<template>
    <time :datetime="props.value ?? undefined">{{ text }}</time>
</template>
