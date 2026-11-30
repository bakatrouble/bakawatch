<script setup lang="ts">
    // Subtitle style dialog: a shadcn dialog that edits the shared subtitle overlay style live
    // (persisted to localStorage). It portals to the body, so its backdrop covers the whole page;
    // while the player is fullscreen it portals into the fullscreen element, the only thing shown.
    import { X } from '@lucide/vue';
    import { useEventListener } from '@vueuse/core';
    import { computed, onMounted, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { ColorPicker } from '@/components/ui/color-picker';
    import {
        DialogClose,
        DialogContent,
        DialogDescription,
        DialogFooter,
        DialogHeader,
        DialogTitle,
        Dialog as UiDialog,
    } from '@/components/ui/dialog';
    import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
    import { Slider } from '@/components/ui/slider';
    import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group';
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
        <dialog-content :to="portalTo" :show-close-button="false" class="sm:max-w-lg">
            <dialog-header>
                <dialog-title>Subtitle style</dialog-title>
                <dialog-description>
                    Changes apply to subtitles at once and are saved on this device.
                </dialog-description>
            </dialog-header>

            <div class="flex flex-col gap-5">
                <div class="flex min-h-16 items-center justify-center rounded-md bg-muted p-3">
                    <div class="skin-subtitles-box" :style="previewStyle">
                        <p class="skin-subtitles-line">Sample subtitle text</p>
                        <p class="skin-subtitles-line">on a second line</p>
                    </div>
                </div>

                <div class="flex flex-col gap-2">
                    <span class="text-sm font-medium">Font</span>
                    <toggle-group
                        v-model="font"
                        type="single"
                        variant="outline"
                        size="sm"
                        aria-label="Font"
                    >
                        <toggle-group-item
                            v-for="option in FONTS"
                            :key="option.value"
                            :value="option.value"
                            class="flex-1"
                        >
                            {{ option.label }}
                        </toggle-group-item>
                    </toggle-group>
                </div>

                <div class="flex flex-col gap-2">
                    <span class="text-sm font-medium">Size ·{{ subtitleStyle.sizePercent }}%</span>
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
                        <span class="text-sm font-medium">Text colour</span>
                        <popover>
                            <popover-trigger as-child>
                                <ui-button
                                    variant="outline"
                                    class="font-mono"
                                    type="button"
                                    aria-label="Text colour"
                                >
                                    <span
                                        class="inline-block size-4 rounded-full border"
                                        :style="{ backgroundColor: subtitleStyle.color }"
                                    />
                                    {{ subtitleStyle.color }}
                                </ui-button>
                            </popover-trigger>
                            <popover-content
                                :to="portalTo"
                                side="top"
                                class="w-auto p-3 select-none"
                            >
                                <color-picker v-model="subtitleStyle.color" opacity />
                            </popover-content>
                        </popover>
                    </div>
                    <div class="flex flex-col gap-2">
                        <span class="text-sm font-medium">Background</span>
                        <popover>
                            <popover-trigger as-child>
                                <ui-button
                                    variant="outline"
                                    class="font-mono"
                                    type="button"
                                    aria-label="Background colour"
                                >
                                    <span
                                        class="inline-block size-4 rounded-full border"
                                        :style="{
                                            backgroundColor: subtitleStyle.background,
                                        }"
                                    />
                                    {{ subtitleStyle.background }}
                                </ui-button>
                            </popover-trigger>
                            <popover-content
                                :to="portalTo"
                                side="top"
                                class="w-auto p-3 select-none"
                            >
                                <color-picker v-model="subtitleStyle.background" opacity />
                            </popover-content>
                        </popover>
                    </div>
                </div>

                <div class="flex flex-col gap-2">
                    <span class="text-sm font-medium">Alignment</span>
                    <toggle-group
                        v-model="align"
                        type="single"
                        variant="outline"
                        size="sm"
                        aria-label="Alignment"
                    >
                        <toggle-group-item
                            v-for="option in ALIGNS"
                            :key="option.value"
                            :value="option.value"
                            class="flex-1"
                        >
                            {{ option.label }}
                        </toggle-group-item>
                    </toggle-group>
                </div>
            </div>

            <dialog-footer>
                <div class="flex w-full items-center justify-between">
                    <ui-button variant="outline" type="button" @click="resetSubtitleStyle">
                        Reset
                    </ui-button>
                    <ui-button type="button" @click="open = false">Done</ui-button>
                </div>
            </dialog-footer>

            <dialog-close as-child>
                <ui-button variant="ghost" size="icon-sm" class="absolute top-3 right-3">
                    <x aria-hidden="true" />
                    <span class="sr-only">Close</span>
                </ui-button>
            </dialog-close>
        </dialog-content>
    </ui-dialog>
</template>
