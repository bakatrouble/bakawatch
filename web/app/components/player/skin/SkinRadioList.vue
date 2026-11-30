<!-- Radio list for the settings submenus (quality, speed). Arrow-key focus
movement is handled by the parent menu's keydown handler (data-menu-item). -->
<script setup lang="ts">
    import { Check } from '@lucide/vue';
    import { Button as UiButton } from '@/components/ui/button';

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
    <ui-button
        v-for="item in items"
        :key="item.value"
        variant="ghost"
        size="sm"
        data-menu-item
        role="menuitemradio"
        :data-testid="`skin-radio-${item.value}`"
        :aria-checked="selected === item.value"
        class="w-full justify-between font-normal focus:bg-accent focus:text-accent-foreground"
        @click="emit('select', item.value)"
    >
        <span>{{ item.label }}</span>
        <check class="size-4" :class="selected === item.value ? 'opacity-100' : 'opacity-0'" />
    </ui-button>
</template>
