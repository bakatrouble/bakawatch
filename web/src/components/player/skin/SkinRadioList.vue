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
        class="flex cursor-pointer items-center justify-between gap-1.5 rounded-[8px] px-2 py-1.5 leading-5 text-start whitespace-nowrap tabular-nums outline-2 outline-transparent -outline-offset-2 transition-[background-color,color] duration-150 hover:bg-[#ffffff1a] focus:bg-[#ffffff1a] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
        @click="emit('select', item.value)"
    >
        <span>{{ item.label }}</span>
        <skin-icon
            name="check"
            class="block h-[18px] w-[18px] shrink-0 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
            :class="selected === item.value ? 'opacity-100' : 'opacity-0'"
        />
    </button>
</template>
