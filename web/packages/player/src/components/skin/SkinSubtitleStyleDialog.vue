<script setup lang="ts">
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { ColorPicker } from '@bakawatch/ui/components/color-picker/index.ts';
import {
    DialogClose,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
    UiDialog,
} from '@bakawatch/ui/components/dialog/index.ts';
import {
    UiPopover,
    PopoverContent,
    PopoverTrigger,
} from '@bakawatch/ui/components/popover/index.ts';
import { UiSlider } from '@bakawatch/ui/components/slider/index.ts';
import { ToggleGroup, ToggleGroupItem } from '@bakawatch/ui/components/toggle-group/index.ts';
// Subtitle style dialog: a shadcn dialog that edits the shared subtitle overlay style live
// (persisted to localStorage). It portals to the body, so its backdrop covers the whole page;
// while the player is fullscreen it portals into the fullscreen element, the only thing shown.
import { X } from '@lucide/vue';
import { useEventListener } from '@vueuse/core';
import { computed, onMounted, ref } from 'vue';

import {
    type SubtitleAlign,
    type SubtitleFont,
    resetSubtitleStyle,
    subtitleOverlayStyle,
    subtitleStyle,
} from '../../subtitle-style';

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
    { label: 'Sans', value: 'sans' },
    { label: 'Serif', value: 'serif' },
    { label: 'Mono', value: 'mono' },
];
const FURIGANA = [
    { label: 'Off', value: 'off' },
    { label: 'Hiragana', value: 'hiragana' },
    { label: 'Romaji', value: 'romaji' },
];
const POSITIONS = [
    { label: 'Top', value: 'top' },
    { label: 'Bottom', value: 'bottom' },
];
const ALIGNS = [
    { label: 'Left', value: 'left' },
    { label: 'Centre', value: 'center' },
    { label: 'Right', value: 'right' },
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
const furigana = computed({
    get: () => subtitleStyle.value.furigana,
    set: (value: string) => {
        // The toggle group emits '' when the active item is pressed again: keep the mode.
        if (value === 'off' || value === 'hiragana' || value === 'romaji') {
            subtitleStyle.value.furigana = value;
        }
    },
});
const secondaryPosition = computed({
    get: () => subtitleStyle.value.secondaryPosition,
    set: (value: string) => {
        if (value === 'top' || value === 'bottom') {
            subtitleStyle.value.secondaryPosition = value;
        }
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
                        <p class="skin-subtitles-line">
                            {{
                                furigana === 'off'
                                    ? 'Sample subtitle text'
                                    : '今日は日本語を勉強します'
                            }}
                        </p>
                        <p class="skin-subtitles-line">
                            {{ furigana === 'off' ? 'on a second line' : '来ない道を一人で歩く' }}
                        </p>
                    </div>
                </div>

                <div class="flex flex-col gap-2">
                    <span class="text-sm font-medium">Furigana</span>
                    <toggle-group
                        v-model="furigana"
                        type="single"
                        variant="outline"
                        size="sm"
                        aria-label="Furigana"
                    >
                        <toggle-group-item
                            v-for="option in FURIGANA"
                            :key="option.value"
                            :value="option.value"
                            class="flex-1"
                        >
                            {{ option.label }}
                        </toggle-group-item>
                    </toggle-group>
                    <span v-if="furigana !== 'off'" class="text-xs text-muted-foreground">
                        Furifont Sans, with okurigana readings. The font choice applies with
                        furigana off.
                    </span>
                </div>

                <div class="flex flex-col gap-2">
                    <span class="text-sm font-medium">Second track</span>
                    <toggle-group
                        v-model="secondaryPosition"
                        type="single"
                        variant="outline"
                        size="sm"
                        aria-label="Second track position"
                    >
                        <toggle-group-item
                            v-for="option in POSITIONS"
                            :key="option.value"
                            :value="option.value"
                            :data-testid="`subtitle-second-${option.value}`"
                            class="flex-1"
                        >
                            {{ option.label }}
                        </toggle-group-item>
                    </toggle-group>
                </div>

                <div v-if="furigana === 'off'" class="flex flex-col gap-2">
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
                    <ui-slider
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
                        <ui-popover>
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
                        </ui-popover>
                    </div>
                    <div class="flex flex-col gap-2">
                        <span class="text-sm font-medium">Background</span>
                        <ui-popover>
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
                        </ui-popover>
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
