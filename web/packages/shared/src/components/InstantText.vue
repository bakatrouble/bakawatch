<script setup lang="ts">
// An instant from the server, shown in the viewer's local time. The text follows
// the value, so the display updates with it. A null value shows `empty`.
import { computed } from 'vue';

import { formatInstantClock, formatInstantDate, formatInstantLocal } from '../utils/instant.ts';

const {
    empty: emptyProp = '',
    kind: kindProp = 'local',
    value: valueProp,
} = defineProps<{
    value: string | null;
    kind?: 'date' | 'local' | 'clock';
    empty?: string;
}>();

const text = computed<string>(() => {
    if (valueProp === null) {
        return emptyProp;
    }
    switch (kindProp) {
        case 'date': {
            return formatInstantDate(valueProp);
        }
        case 'clock': {
            return formatInstantClock(valueProp);
        }
        default: {
            return formatInstantLocal(valueProp);
        }
    }
});
</script>

<template>
    <time :datetime="valueProp ?? undefined">{{ text }}</time>
</template>
