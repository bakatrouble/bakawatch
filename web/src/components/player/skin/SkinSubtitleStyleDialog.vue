// Subtitle style dialog (SYNC-182): a Nuxt UI modal that edits the shared subtitle overlay style //
live (persisted to localStorage). portal is off so the modal renders inside the player and stays //
visible in fullscreen; the overlay is blurred.
<script setup lang="ts">
    import UButton from '@nuxt/ui/components/Button.vue';
    import UInput from '@nuxt/ui/components/Input.vue';
    import UModal from '@nuxt/ui/components/Modal.vue';
    import URadioGroup from '@nuxt/ui/components/RadioGroup.vue';
    import USlider from '@nuxt/ui/components/Slider.vue';
    import { computed } from 'vue';
    import {
        resetSubtitleStyle,
        type SubtitleAlign,
        type SubtitleFont,
        subtitleOverlayStyle,
        subtitleStyle,
    } from '../../../player/subtitle-style';

    const open = defineModel<boolean>('open', { required: true });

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

    // The slider works on arrays; the settings store a single number.
    const sizeValue = computed({
        get: () => [subtitleStyle.value.sizePercent],
        set: (value: number[]) => {
            subtitleStyle.value.sizePercent = value[0] ?? 100;
        },
    });
    const opacityValue = computed({
        get: () => [subtitleStyle.value.backgroundOpacity],
        set: (value: number[]) => {
            subtitleStyle.value.backgroundOpacity = value[0] ?? 75;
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
        :portal="false"
        :ui="{
            overlay: 'z-40 bg-black/60 backdrop-blur-lg backdrop-saturate-125',
            content: 'z-50 skin-surface bg-skin-surface rounded-[20px] text-white',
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
                    <span class="text-sm text-white/65">Font</span>
                    <u-radio-group
                        v-model="font"
                        :items="FONTS"
                        orientation="horizontal"
                        variant="table"
                        legend="Font"
                    />
                </div>

                <div class="flex flex-col gap-2">
                    <span class="text-sm text-white/65"
                        >Size · {{ subtitleStyle.sizePercent }}%</span
                    >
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
                        <span class="text-sm text-white/65">Background</span>
                        <u-input
                            v-model="subtitleStyle.background"
                            type="color"
                            class="w-14"
                            aria-label="Background colour"
                        />
                    </div>
                    <div class="flex min-w-0 flex-1 flex-col gap-2">
                        <span class="text-sm text-white/65">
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
                    <span class="text-sm text-white/65">Alignment</span>
                    <u-radio-group
                        v-model="align"
                        :items="ALIGNS"
                        orientation="horizontal"
                        variant="table"
                        legend="Alignment"
                    />
                </div>
            </div>
        </template>
        <template #footer>
            <div class="flex w-full items-center justify-between">
                <u-button color="neutral" variant="ghost" type="button" @click="resetSubtitleStyle">
                    Reset
                </u-button>
                <u-button color="neutral" type="button" @click="open = false">Done</u-button>
            </div>
        </template>
    </u-modal>
</template>
