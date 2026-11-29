// Subtitle style dialog: a shadcn dialog that edits the shared subtitle overlay style // live
(persisted to localStorage). It portals to the body, so its blurred backdrop covers the whole //
page; while the player is fullscreen it portals into the fullscreen element, the only thing shown.
<script setup lang="ts">
    import { XIcon } from '@lucide/vue';
    import { useEventListener } from '@vueuse/core';
    import {
        DialogContent as DialogContentPrimitive,
        DialogPortal,
        PopoverContent as PopoverContentPrimitive,
        PopoverPortal,
    } from 'reka-ui';
    import { computed, onMounted, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { ColorPicker } from '@/components/ui/color-picker';
    import {
        DialogClose,
        DialogDescription,
        DialogFooter,
        DialogHeader,
        DialogOverlay,
        DialogTitle,
        Dialog as UiDialog,
    } from '@/components/ui/dialog';
    import { Popover, PopoverTrigger } from '@/components/ui/popover';
    import { Slider } from '@/components/ui/slider';
    import {
        resetSubtitleStyle,
        type SubtitleAlign,
        type SubtitleFont,
        subtitleOverlayStyle,
        subtitleStyle,
    } from '../../../player/subtitle-style';

    const open = defineModel<boolean>('open', { required: true });

    // Body by default (undefined); the fullscreen element while the player is fullscreen.
    const inFullscreen = ref(false);
    const portalTo = computed<string | undefined>(() =>
        inFullscreen.value ? ':fullscreen' : undefined,
    );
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
    <ui-dialog v-model:open="open">
        <dialog-portal :to="portalTo">
            <dialog-overlay class="bg-black/60 backdrop-blur-lg backdrop-saturate-125" />
            <dialog-content-primitive
                class="light fixed top-[50%] left-[50%] z-50 grid w-full max-w-[calc(100%-2rem)] translate-[-50%] gap-0 rounded-[12px] border-0 bg-white/35 p-0 text-white shadow-skin-popover backdrop-blur-lg backdrop-saturate-125 duration-200 sm:max-w-lg"
            >
                <dialog-header class="border-b border-skin-edge p-4 text-left shadow-skin-divider">
                    <dialog-title>Subtitle style</dialog-title>
                    <dialog-description>
                        Changes apply to subtitles at once and are saved on this device.
                    </dialog-description>
                </dialog-header>
                <div class="p-4">
                    <div class="flex flex-col gap-5">
                        <div
                            class="flex min-h-16 items-center justify-center rounded-md bg-black/60 p-3"
                        >
                            <div class="skin-subtitles-box" :style="previewStyle">
                                <p class="skin-subtitles-line">Sample subtitle text</p>
                                <p class="skin-subtitles-line">on a second line</p>
                            </div>
                        </div>

                        <div class="flex flex-col gap-2">
                            <span class="text-sm text-white">Font</span>
                            <fieldset aria-label="Font" class="m-0 flex gap-2 border-0 p-0">
                                <ui-button
                                    v-for="option in FONTS"
                                    :key="option.value"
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
                                </ui-button>
                            </fieldset>
                        </div>

                        <div class="flex flex-col gap-2">
                            <span class="text-sm text-white"
                                >Size · {{ subtitleStyle.sizePercent }}%</span
                            >
                            <slider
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
                                <popover>
                                    <popover-trigger as-child>
                                        <ui-button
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
                                        </ui-button>
                                    </popover-trigger>
                                    <popover-portal :to="portalTo">
                                        <popover-content-primitive
                                            side="top"
                                            class="z-50 w-auto rounded-md border bg-card p-0 text-card-foreground shadow-md outline-hidden select-none"
                                        >
                                            <div class="p-3">
                                                <color-picker v-model="subtitleStyle.color" />
                                            </div>
                                        </popover-content-primitive>
                                    </popover-portal>
                                </popover>
                            </div>
                            <div class="flex flex-col gap-2">
                                <span class="text-sm text-white">Background</span>
                                <popover>
                                    <popover-trigger as-child>
                                        <ui-button
                                            variant="outline"
                                            class="bg-white/15 font-mono hover:bg-white/25 active:bg-white/20"
                                            type="button"
                                            aria-label="Background colour"
                                        >
                                            <span
                                                class="inline-block size-4 rounded-full border border-white/40"
                                                :style="{
                                                    backgroundColor: subtitleStyle.background,
                                                }"
                                            />
                                            {{ subtitleStyle.background }}
                                        </ui-button>
                                    </popover-trigger>
                                    <popover-portal :to="portalTo">
                                        <popover-content-primitive
                                            side="top"
                                            class="z-50 w-auto rounded-md border bg-card p-0 text-card-foreground shadow-md outline-hidden select-none"
                                        >
                                            <div class="p-3">
                                                <color-picker v-model="subtitleStyle.background" />
                                            </div>
                                        </popover-content-primitive>
                                    </popover-portal>
                                </popover>
                            </div>
                            <div class="flex min-w-0 flex-1 flex-col gap-2">
                                <span class="text-sm text-white">
                                    Opacity · {{ subtitleStyle.backgroundOpacity }}%
                                </span>
                                <slider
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
                                <ui-button
                                    v-for="option in ALIGNS"
                                    :key="option.value"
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
                                </ui-button>
                            </fieldset>
                        </div>
                    </div>
                </div>
                <dialog-footer class="border-t border-skin-edge p-4 shadow-skin-divider">
                    <div class="flex w-full items-center justify-between">
                        <ui-button
                            variant="outline"
                            type="button"
                            class="bg-white/15 hover:bg-white/25 active:bg-white/20"
                            @click="resetSubtitleStyle"
                        >
                            Reset
                        </ui-button>
                        <ui-button type="button" variant="secondary" @click="open = false"
                            >Done</ui-button
                        >
                    </div>
                </dialog-footer>
                <dialog-close
                    class="absolute top-4 right-4 rounded-sm opacity-70 ring-offset-background transition-opacity hover:opacity-100 focus:ring-2 focus:ring-ring focus:ring-offset-2 focus:outline-hidden"
                >
                    <x-icon class="size-4" aria-hidden="true" />
                    <span class="sr-only">Close</span>
                </dialog-close>
            </dialog-content-primitive>
        </dialog-portal>
    </ui-dialog>
</template>
