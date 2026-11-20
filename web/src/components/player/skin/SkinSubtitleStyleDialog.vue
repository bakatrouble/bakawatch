// Subtitle style dialog (SYNC-182): edits the shared subtitle overlay // style live (persisted to
localStorage). Rendered inside the skin root so // it works in fullscreen; never teleported to body.
<script setup lang="ts">
    import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue';
    import {
        resetSubtitleStyle,
        type SubtitleAlign,
        type SubtitleFont,
        subtitleOverlayStyle,
        subtitleStyle,
    } from '../../../player/subtitle-style';

    const emit = defineEmits<(e: 'close') => void>();

    const dialogRef = ref<HTMLDivElement | null>(null);
    const titleId = 'skin-subtitle-style-title';
    const previewStyle = () => subtitleOverlayStyle(subtitleStyle.value);

    const FONTS: { value: SubtitleFont; label: string }[] = [
        { value: 'sans', label: 'Sans' },
        { value: 'serif', label: 'Serif' },
        { value: 'mono', label: 'Mono' },
    ];
    const ALIGNS: { value: SubtitleAlign; label: string }[] = [
        { value: 'left', label: 'Left' },
        { value: 'center', label: 'Centre' },
        { value: 'right', label: 'Right' },
    ];

    function close(): void {
        // Capture the host before emit: unmount clears dialogRef.
        const host = dialogRef.value?.closest('video-player') ?? null;
        emit('close');
        // Return focus to the settings button that opened the dialog.
        void nextTick().then(() => {
            try {
                host?.querySelector<HTMLElement>('.skin-settings-menu-trigger')?.focus();
            } catch {
                // Settings button gone (tiny layout); leave focus alone.
            }
        });
    }

    function onKeyDown(event: KeyboardEvent): void {
        if (event.key === 'Escape') {
            event.stopPropagation();
            close();
        }
    }

    onMounted(() => {
        document.addEventListener('keydown', onKeyDown, true);
        void nextTick().then(() => {
            dialogRef.value?.focus();
        });
    });

    onBeforeUnmount(() => {
        document.removeEventListener('keydown', onKeyDown, true);
    });
</script>

<template>
    <div class="skin-subtitle-style-layer">
        <button
            type="button"
            class="skin-subtitle-style-scrim"
            aria-label="Close subtitle style settings"
            @click="close"
        />
        <div
            ref="dialogRef"
            role="dialog"
            aria-modal="true"
            :aria-labelledby="titleId"
            tabindex="-1"
            class="skin-subtitle-style-dialog skin-surface"
        >
            <p :id="titleId" class="skin-subtitle-style-title">Subtitle style</p>
            <div class="skin-subtitle-style-preview" :style="previewStyle()">
                <p class="m-0">Sample subtitle text</p>
            </div>
            <fieldset class="skin-subtitle-style-group">
                <legend class="skin-subtitle-style-label">Font</legend>
                <div class="skin-subtitle-style-segmented">
                    <button
                        v-for="font in FONTS"
                        :key="font.value"
                        type="button"
                        class="skin-subtitle-style-option"
                        :aria-pressed="subtitleStyle.font === font.value"
                        :class="subtitleStyle.font === font.value ? 'is-active' : ''"
                        @click="subtitleStyle.font = font.value"
                    >
                        {{ font.label }}
                    </button>
                </div>
            </fieldset>
            <label class="skin-subtitle-style-field">
                <span class="skin-subtitle-style-label"
                    >Size · {{ subtitleStyle.sizePercent }}%</span
                >
                <input
                    v-model.number="subtitleStyle.sizePercent"
                    type="range"
                    min="50"
                    max="200"
                    step="10"
                    class="skin-subtitle-style-range"
                >
            </label>
            <div class="skin-subtitle-style-row">
                <label class="skin-subtitle-style-field">
                    <span class="skin-subtitle-style-label">Background</span>
                    <input
                        v-model="subtitleStyle.background"
                        type="color"
                        class="skin-subtitle-style-color"
                    >
                </label>
                <label class="skin-subtitle-style-field">
                    <span class="skin-subtitle-style-label"
                        >Opacity · {{ subtitleStyle.backgroundOpacity }}%</span
                    >
                    <input
                        v-model.number="subtitleStyle.backgroundOpacity"
                        type="range"
                        min="0"
                        max="100"
                        step="1"
                        class="skin-subtitle-style-range"
                    >
                </label>
            </div>
            <fieldset class="skin-subtitle-style-group">
                <legend class="skin-subtitle-style-label">Alignment</legend>
                <div class="skin-subtitle-style-segmented">
                    <button
                        v-for="align in ALIGNS"
                        :key="align.value"
                        type="button"
                        class="skin-subtitle-style-option"
                        :aria-pressed="subtitleStyle.align === align.value"
                        :class="subtitleStyle.align === align.value ? 'is-active' : ''"
                        @click="subtitleStyle.align = align.value"
                    >
                        {{ align.label }}
                    </button>
                </div>
            </fieldset>
            <div class="skin-subtitle-style-footer">
                <button type="button" class="skin-subtitle-style-reset" @click="resetSubtitleStyle">
                    Reset
                </button>
                <button type="button" class="skin-subtitle-style-done" @click="close">Done</button>
            </div>
        </div>
    </div>
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-subtitle-style-layer {
        @apply absolute inset-0 z-50 grid place-items-center p-6;
    }

    .skin-subtitle-style-scrim {
        @apply absolute inset-0 cursor-default border-0 bg-black/60 p-0 backdrop-blur-lg backdrop-saturate-125;
    }

    .skin-subtitle-style-dialog {
        @apply relative flex w-[calc(100%-24px)] max-w-80 flex-col gap-3 rounded-[20px] bg-skin-surface p-4 text-white outline-none;
    }

    .skin-subtitle-style-title {
        @apply m-0 text-[15px] font-semibold;
    }

    .skin-subtitle-style-preview {
        @apply grid min-h-16 place-items-center rounded-[12px] px-3 py-2 text-[13px] leading-snug;
    }

    .skin-subtitle-style-group {
        @apply m-0 flex flex-col gap-1.5 border-0 p-0;
    }

    .skin-subtitle-style-label {
        @apply p-0 text-[13px] text-white/65;
    }

    .skin-subtitle-style-segmented {
        @apply flex gap-1 rounded-full bg-black/40 p-1;
    }

    .skin-subtitle-style-option {
        @apply flex-1 cursor-pointer rounded-full border-0 bg-transparent px-2 py-1.5 text-[13px] text-white/75 transition-[background-color,color] duration-150 hover:bg-skin-surface-hover hover:text-white focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white;
    }

    .skin-subtitle-style-option.is-active {
        @apply bg-white font-medium text-black;
    }

    .skin-subtitle-style-field {
        @apply flex min-w-0 flex-1 flex-col gap-1.5;
    }

    .skin-subtitle-style-row {
        @apply flex items-end gap-3;
    }

    .skin-subtitle-style-range {
        @apply w-full accent-white;
    }

    .skin-subtitle-style-color {
        @apply h-9 w-14 cursor-pointer rounded-[8px] border border-skin-edge bg-black/40 p-1;
    }

    .skin-subtitle-style-footer {
        @apply mt-1 flex items-center justify-between;
    }

    .skin-subtitle-style-reset {
        @apply cursor-pointer rounded-full border-0 bg-transparent px-4 py-1.5 text-[13px] font-medium text-white/75 transition-[background-color,color] duration-150 hover:bg-skin-surface-hover hover:text-white focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white;
    }

    .skin-subtitle-style-done {
        @apply cursor-pointer rounded-full border-0 bg-white px-4 py-1.5 text-[13px] font-medium text-black transition-[background-color] duration-150 hover:bg-white/85 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white;
    }
</style>
