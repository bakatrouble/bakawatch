// Bottom control bar: backdrop gradients, floating control content, and // the responsive
primary/secondary groups. Wide containers render one bar; // narrow ones split into a bottom primary
pill and a top secondary pill.
<script setup lang="ts">
    import type { ChapterMark } from '../../../player/chapters';
    import type { SponsorMark } from '../../../player/sponsorblock';
    import SkinCaptionsButton from './SkinCaptionsButton.vue';
    import SkinPlayButton from './SkinPlayButton.vue';
    import SkinSettingsMenu from './SkinSettingsMenu.vue';
    import SkinSponsorSkip from './SkinSponsorSkip.vue';
    import SkinTimeDisplay from './SkinTimeDisplay.vue';
    import SkinTimeSlider from './SkinTimeSlider.vue';
    import SkinTopControls from './SkinTopControls.vue';
    import SkinVolumeControl from './SkinVolumeControl.vue';

    withDefaults(
        defineProps<{
            visible?: boolean;
            started?: boolean;
            narrow?: boolean;
            lt200?: boolean;
            lt240?: boolean;
            lt280?: boolean;
            lt360?: boolean;
            lt384?: boolean;
            lt480?: boolean;
            fullscreenSupported?: boolean;
            isFullscreen?: boolean;
            // Chapters of the current item; fewer than two draws no chapter UI.
            chapters?: ChapterMark[];
            // SponsorBlock segments of the item the room shows.
            sponsorMarks?: SponsorMark[];
        }>(),
        {
            chapters: () => [],
            sponsorMarks: () => [],
            visible: true,
            started: false,
            narrow: false,
            lt200: false,
            lt240: false,
            lt280: false,
            lt360: false,
            lt384: false,
            lt480: false,
            fullscreenSupported: false,
            isFullscreen: false,
        },
    );
    const emit = defineEmits<{
        (e: 'toggle-fullscreen'): void;
        (e: 'menu-open', open: boolean): void;
        (e: 'poke'): void;
    }>();

    // Frosted pill background. Rendered as a sibling layer *behind* the controls rather
    // than on the pill itself: a backdrop-filtered ancestor cancels backdrop-filter on the
    // popups nested inside the bar (Chromium), so the settings menu, volume popover and
    // tooltips would lose their blur.
    const SURFACE_BG =
        'pointer-events-none absolute inset-0 rounded-full bg-skin-surface shadow-skin-popover backdrop-blur-lg backdrop-saturate-125';
</script>

<template>
    <div class="contents" @pointermove="emit('poke')">
        <div
            class="skin-control-bar-scrim"
            :class="visible && started ? 'opacity-100' : 'invisible opacity-0'"
            aria-hidden="true"
        >
            <span v-if="narrow" class="skin-control-bar-top-scrim" aria-hidden="true" />
        </div>
        <div
            class="skin-control-bar-pill transition-[filter,opacity,scale,translate] duration-50 ease-out text-shadow-skin-bar"
            :class="[
                narrow
                    ? 'contents'
                    : 'absolute inset-x-3 bottom-3 flex items-center rounded-full p-1 text-white',
                !started ? 'invisible opacity-0' : '',
                started && !visible
                    ? 'pointer-events-none translate-y-1 scale-95 opacity-0 pointer-fine:blur-sm pointer-fine:duration-150'
                    : '',
            ]"
        >
            <div v-if="!narrow" aria-hidden="true" :class="SURFACE_BG" />
            <div
                :class="
                    narrow
                        ? 'absolute inset-x-2 bottom-2 flex items-center rounded-full p-0.5 text-white transition-[filter,opacity,scale,translate] duration-50 ease-out ' +
                          (started && !visible
                              ? 'pointer-events-none translate-y-1 scale-95 opacity-0 pointer-fine:blur-sm pointer-fine:duration-150'
                              : '')
                        : 'contents'
                "
            >
                <div v-if="narrow" aria-hidden="true" :class="SURFACE_BG" />
                <skin-play-button />
                <skin-volume-control class="ml-px" />
                <div
                    class="relative flex flex-1 items-center gap-2.5"
                    :class="[
                        narrow ? 'px-2' : 'px-3',
                        lt200
                            ? 'flex-none px-0 [&_.video-controls-current-time-value]:hidden [&_.video-controls-remaining-time-value]:hidden [&_.video-controls-time-slider]:hidden'
                            : '',
                        lt240 && !lt200 ? 'pr-3.5' : '',
                        lt384 ? '[&_.video-controls-remaining-time-value]:hidden' : '',
                        lt384 ? '[&_.skin-chapter-title]:hidden' : '',
                    ]"
                >
                    <skin-time-display part="current" />
                    <skin-time-display
                        v-if="chapters.length > 1"
                        part="chapter"
                        :chapters="chapters"
                    />
                    <skin-time-slider
                        v-show="!lt200"
                        class="min-w-0"
                        :chapters="chapters"
                        :sponsor-marks="sponsorMarks"
                    />
                    <skin-sponsor-skip v-if="!lt200" :marks="sponsorMarks" />
                    <skin-time-display part="remaining" />
                </div>
                <skin-captions-button v-if="!narrow" />
                <skin-settings-menu
                    :compact="lt240 || lt360"
                    :class="narrow ? '' : 'ml-px'"
                    @open-change="emit('menu-open', $event)"
                />
            </div>
            <div
                :class="
                    narrow
                        ? 'absolute top-2 right-2 flex items-center gap-px rounded-full p-0.5 text-white transition-[filter,opacity,scale,translate] duration-50 ease-out ' +
                          (started && !visible
                              ? 'pointer-events-none -translate-y-1 scale-95 opacity-0 pointer-fine:blur-sm pointer-fine:duration-150'
                              : '')
                        : 'static flex items-center gap-px p-0'
                "
            >
                <div v-if="narrow" aria-hidden="true" :class="SURFACE_BG" />
                <skin-top-controls
                    :fullscreen-supported="fullscreenSupported"
                    :is-fullscreen="isFullscreen"
                    @toggle-fullscreen="emit('toggle-fullscreen')"
                />
            </div>
        </div>
    </div>
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-control-bar-scrim {
        @apply pointer-events-none absolute inset-0 bg-[linear-gradient(to_top_in_oklab,var(--color-skin-scrim-gradient-1),var(--color-skin-scrim-gradient-2)_25%,var(--color-skin-scrim-gradient-3)_50%,var(--color-skin-scrim-gradient-4)_75%,transparent)] bg-size-[100%_max(50%,240px)] bg-bottom bg-no-repeat transition-opacity duration-50 ease-out;
    }

    .skin-control-bar-top-scrim {
        @apply absolute inset-x-0 top-0 h-[max(40%,160px)] bg-[linear-gradient(to_bottom_in_oklab,var(--color-skin-scrim-gradient-top-1),var(--color-skin-scrim-gradient-top-2)_25%,var(--color-skin-scrim-gradient-top-3)_50%,var(--color-skin-scrim-gradient-top-4)_75%,transparent)];
    }
</style>
