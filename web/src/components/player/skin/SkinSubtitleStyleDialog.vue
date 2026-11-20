// Subtitle style dialog (SYNC-182): a Nuxt UI modal that edits the shared subtitle overlay style //
live (persisted to localStorage). It portals to the body, so its blurred backdrop covers the whole
// page; while the player is fullscreen it portals into the fullscreen element, the only thing
shown.
<script setup lang="ts">
    import UButton from '@nuxt/ui/components/Button.vue';
    import UColorPicker from '@nuxt/ui/components/ColorPicker.vue';
    import UModal from '@nuxt/ui/components/Modal.vue';
    import UPopover from '@nuxt/ui/components/Popover.vue';
    import USlider from '@nuxt/ui/components/Slider.vue';
    import { useEventListener } from '@vueuse/core';
    import { computed, onMounted, ref } from 'vue';
    import {
        resetSubtitleStyle,
        type SubtitleAlign,
        type SubtitleFont,
        subtitleOverlayStyle,
        subtitleStyle,
    } from '../../../player/subtitle-style';

    const open = defineModel<boolean>('open', { required: true });

    // Body by default; the fullscreen element while the player is fullscreen.
    const inFullscreen = ref(false);
    const portal = computed<boolean | string>(() => (inFullscreen.value ? ':fullscreen' : true));
    function syncFullscreen(): void {
        inFullscreen.value = document.fullscreenElement !== null;
    }
    onMounted(syncFullscreen);
    useEventListener(document, 'fullscreenchange', syncFullscreen);

    const FONTS = [
        { value: 'sans', label: 'Sans' },
        { value: 'serif', label: 'Serif' },
        { value: 'mono', label: 'Mono' },
    ];
    const ALIGNS = [
        { value: 'left', label: 'Left' },
        { value: 'center', label: 'Centre' },
        { value: 'right', label: 'Right' },
    ];

    // The slider reads an array but emits a plain number when it has one thumb; the settings
    // store a single number. Both forms are accepted.
    const sizeValue = computed({
        get: () => [subtitleStyle.value.sizePercent],
        set: (value: number | number[]) => {
            subtitleStyle.value.sizePercent = (Array.isArray(value) ? value[0] : value) ?? 100;
        },
    });
    const opacityValue = computed({
        get: () => [subtitleStyle.value.backgroundOpacity],
        set: (value: number | number[]) => {
            subtitleStyle.value.backgroundOpacity = (Array.isArray(value) ? value[0] : value) ?? 75;
        },
    });
    const font = computed({
        get: () => subtitleStyle.value.font,
        set: (value: string) => {
            subtitleStyle.value.font = value as SubtitleFont;
        },
    });
    const align = computed({
        get: () => subtitleStyle.value.align,
        set: (value: string) => {
            subtitleStyle.value.align = value as SubtitleAlign;
        },
    });
    const previewStyle = computed(() => subtitleOverlayStyle(subtitleStyle.value));
</script>

<template>
    <u-modal
        v-model:open="open"
        title="Subtitle style"
        description="Changes apply to subtitles at once and are saved on this device."
        :portal="portal"
        :ui="{
            overlay: 'bg-black/60 backdrop-blur-lg backdrop-saturate-125',
            header: 'border-b border-skin-edge shadow-skin-divider',
            footer: 'border-t border-skin-edge shadow-skin-divider',
            content:
                'light rounded-[12px] bg-white/35 text-white backdrop-blur-lg backdrop-saturate-125 shadow-skin-popover',
        }"
    >
        <template #body>
            <div class="flex flex-col gap-5">
                <div class="flex min-h-16 items-center justify-center rounded-md bg-black/60 p-3">
                    <p class="m-0 text-center leading-snug" :style="previewStyle">
                        Sample subtitle text
                    </p>
                </div>

                <div class="flex flex-col gap-2">
                    <span class="text-sm text-white">Font</span>
                    <fieldset aria-label="Font" class="m-0 flex gap-2 border-0 p-0">
                        <u-button
                            v-for="option in FONTS"
                            :key="option.value"
                            color="neutral"
                            variant="outline"
                            type="button"
                            :aria-pressed="font === option.value"
                            :class="
                                font === option.value
                                    ? 'bg-primary/30 text-primary-foreground hover:bg-primary/40 active:bg-primary/30'
                                    : 'bg-white/15 hover:bg-white/25 active:bg-white/20'
                            "
                            class="flex-1 justify-center"
                            @click="font = option.value"
                        >
                            {{ option.label }}
                        </u-button>
                    </fieldset>
                </div>

                <div class="flex flex-col gap-2">
                    <span class="text-sm text-white">Size · {{ subtitleStyle.sizePercent }}%</span>
                    <u-slider
                        v-model="sizeValue"
                        :min="50"
                        :max="200"
                        :step="10"
                        aria-label="Subtitle size"
                    />
                </div>

                <div class="flex items-end gap-4">
                    <div class="flex flex-col gap-2">
                        <span class="text-sm text-white">Text colour</span>
                        <u-popover
                            :portal="portal"
                            :ui="{
                                content: 'light select-none bg-card text-card-foreground',
                            }"
                            :content="{ side: 'top' }"
                        >
                            <u-button
                                color="neutral"
                                variant="outline"
                                class="bg-white/15 font-mono hover:bg-white/25 active:bg-white/20"
                                type="button"
                                aria-label="Text colour"
                            >
                                <span
                                    class="inline-block size-4 rounded-full border border-white/40"
                                    :style="{ backgroundColor: subtitleStyle.color }"
                                />
                                {{ subtitleStyle.color }}
                            </u-button>
                            <template #content>
                                <div class="p-3">
                                    <u-color-picker v-model="subtitleStyle.color" format="hex" />
                                </div>
                            </template>
                        </u-popover>
                    </div>
                    <div class="flex flex-col gap-2">
                        <span class="text-sm text-white">Background</span>
                        <u-popover
                            :portal="portal"
                            :ui="{
                                content: 'light select-none bg-card text-card-foreground',
                            }"
                            :content="{ side: 'top' }"
                        >
                            <u-button
                                color="neutral"
                                variant="outline"
                                class="bg-white/15 font-mono hover:bg-white/25 active:bg-white/20"
                                type="button"
                                aria-label="Background colour"
                            >
                                <span
                                    class="inline-block size-4 rounded-full border border-white/40"
                                    :style="{ backgroundColor: subtitleStyle.background }"
                                />
                                {{ subtitleStyle.background }}
                            </u-button>
                            <template #content>
                                <div class="p-3">
                                    <u-color-picker
                                        v-model="subtitleStyle.background"
                                        format="hex"
                                    />
                                </div>
                            </template>
                        </u-popover>
                    </div>
                    <div class="flex min-w-0 flex-1 flex-col gap-2">
                        <span class="text-sm text-white">
                            Opacity · {{ subtitleStyle.backgroundOpacity }}%
                        </span>
                        <u-slider
                            v-model="opacityValue"
                            :min="0"
                            :max="100"
                            :step="1"
                            aria-label="Background opacity"
                        />
                    </div>
                </div>

                <div class="flex flex-col gap-2">
                    <span class="text-sm text-white">Alignment</span>
                    <fieldset aria-label="Alignment" class="m-0 flex gap-2 border-0 p-0">
                        <u-button
                            v-for="option in ALIGNS"
                            :key="option.value"
                            color="neutral"
                            variant="outline"
                            type="button"
                            :aria-pressed="align === option.value"
                            :class="
                                align === option.value
                                    ? 'bg-primary/30 text-primary-foreground hover:bg-primary/40 active:bg-primary/30'
                                    : 'bg-white/15 hover:bg-white/25 active:bg-white/20'
                            "
                            class="flex-1 justify-center"
                            @click="align = option.value"
                        >
                            {{ option.label }}
                        </u-button>
                    </fieldset>
                </div>
            </div>
        </template>
        <template #footer>
            <div class="flex w-full items-center justify-between">
                <u-button
                    color="neutral"
                    variant="outline"
                    type="button"
                    class="bg-white/15 hover:bg-white/25 active:bg-white/20"
                    @click="resetSubtitleStyle"
                >
                    Reset
                </u-button>
                <u-button
                    color="neutral"
                    type="button"
                    class="bg-white/80 text-black hover:bg-white/90 active:bg-white/70"
                    @click="open = false"
                    >Done</u-button
                >
            </div>
        </template>
    </u-modal>
    <!-- Popover content lands here, after the modal, so it paints above it (element order). -->
</template>
