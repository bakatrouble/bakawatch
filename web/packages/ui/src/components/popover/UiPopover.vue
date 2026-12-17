<script setup lang="ts">
defineOptions({ name: 'UiPopover' });
import { type StorageLike, useStorage } from '@vueuse/core';
import {
    type PopoverRootEmits,
    type PopoverRootProps,
    PopoverRoot,
    useForwardPropsEmits,
} from 'reka-ui';
import { computed, onMounted, provide, ref, toRef, useId, watch } from 'vue';

import { POPOVER_INJECTION_KEY, type PopoverCloseBehavior } from './context';

const NO_STORAGE: StorageLike = { getItem: () => null, removeItem: () => {}, setItem: () => {} };

const props = withDefaults(
    defineProps<
        PopoverRootProps & {
            persist?: string | boolean;
            closeBehavior?: PopoverCloseBehavior;
        }
    >(),
    {
        // Vue casts an absent Boolean prop to false; an explicit undefined keeps the popover uncontrolled.
        closeBehavior: 'auto',
        open: undefined,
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

// Persistence is chosen once, at setup: without a key, or without localStorage, the flag goes to a
// store that keeps nothing.
const storage: StorageLike =
    props.persist === false || typeof localStorage === 'undefined' ? NO_STORAGE : localStorage;
const storedOpen = useStorage(() => storageKey.value ?? '', false, storage, {
    listenToStorageChanges: false,
    writeDefaults: false,
});

const localOpen = ref<boolean>(props.defaultOpen ?? false);

onMounted(() => {
    if (!storedOpen.value) {
        return;
    }
    localOpen.value = true;
    if (props.open === undefined) {
        emits('update:open', true);
    }
});

watch(
    () => (props.open === undefined ? localOpen.value : props.open),
    (isOpen) => {
        storedOpen.value = isOpen;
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
