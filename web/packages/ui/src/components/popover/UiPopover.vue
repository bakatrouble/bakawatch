<script setup lang="ts">
defineOptions({ name: 'UiPopover' });
import {
    type PopoverRootEmits,
    type PopoverRootProps,
    PopoverRoot,
    useForwardPropsEmits,
} from 'reka-ui';
import { computed, onMounted, provide, ref, toRef, useId, watch } from 'vue';

import { POPOVER_INJECTION_KEY, type PopoverCloseBehavior } from './context';

const props = withDefaults(
    defineProps<
        PopoverRootProps & {
            persist?: string | boolean;
            closeBehavior?: PopoverCloseBehavior;
        }
    >(),
    {
        closeBehavior: 'auto',
        persist: false,
    },
);

const emits = defineEmits<PopoverRootEmits>();

provide(POPOVER_INJECTION_KEY, {
    closeBehavior: toRef(props, 'closeBehavior'),
});

const autoId = useId();
const storageKey = computed(() => {
    if (props.persist === false) {
        return null;
    }
    if (props.persist === true) {
        return `uipkge-popover-${autoId}`;
    }
    return props.persist;
});

const localOpen = ref<boolean>(props.defaultOpen ?? false);

onMounted(() => {
    if (!storageKey.value || typeof localStorage === 'undefined') {
        return;
    }
    if (localStorage.getItem(storageKey.value) === '1') {
        localOpen.value = true;
        if (props.open === undefined) {
            emits('update:open', true);
        }
    }
});

watch(
    () => (props.open === undefined ? localOpen.value : props.open),
    (isOpen) => {
        if (!storageKey.value || typeof localStorage === 'undefined') {
            return;
        }
        if (isOpen) {
            localStorage.setItem(storageKey.value, '1');
        } else {
            localStorage.removeItem(storageKey.value);
        }
    },
);

const forwarded = useForwardPropsEmits(
    computed(() => ({
        defaultOpen: props.defaultOpen,
        modal: props.modal,
        open: props.open,
    })),
    emits,
);

function onUpdateOpen(value: boolean) {
    localOpen.value = value;
    emits('update:open', value);
}
</script>

<template>
    <popover-root
        v-slot="slotProps"
        data-uipkge
        data-slot="popover"
        v-bind="forwarded"
        @update:open="onUpdateOpen"
    >
        <slot v-bind="slotProps" />
    </popover-root>
</template>
