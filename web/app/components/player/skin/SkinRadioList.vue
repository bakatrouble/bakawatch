// Radio list for the settings submenus (quality, speed). Arrow-key focus // movement is handled by
the parent menu's keydown handler (data-menu-item).
<script setup lang="ts">
    import SkinIcon from './SkinIcon';

    interface RadioItem {
        value: string;
        label: string;
    }

    defineProps<{
        items: RadioItem[];
        selected: string;
    }>();
    const emit = defineEmits<(e: 'select', value: string) => void>();
</script>

<template>
    <button
        v-for="item in items"
        :key="item.value"
        type="button"
        data-menu-item
        role="menuitemradio"
        :aria-checked="selected === item.value"
        class="skin-menu-item"
        @click="emit('select', item.value)"
    >
        <span>{{ item.label }}</span>
        <skin-icon
            name="check"
            class="skin-menu-icon size-4.5"
            :class="selected === item.value ? 'opacity-100' : 'opacity-0'"
        />
    </button>
</template>
