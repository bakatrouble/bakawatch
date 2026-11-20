// Bottom control bar: backdrop gradients, floating control content, and // the responsive
primary/secondary groups. Wide containers render one bar; // narrow ones split into a bottom primary
pill and a top secondary pill.
<script setup lang="ts">
    import SkinCaptionsButton from './SkinCaptionsButton.vue';
    import SkinPlayButton from './SkinPlayButton.vue';
    import SkinSettingsMenu from './SkinSettingsMenu.vue';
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
        }>(),
        {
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
        'pointer-events-none absolute inset-0 -z-10 rounded-full bg-[#ffffff1a] shadow-[0_0_0_1px_#0000001a,0_1px_3px_0_#00000026,0_1px_2px_-1px_#00000026,inset_0_1px_0_0_#ffffff1a,inset_0_0_0_1px_#ffffff0d] backdrop-blur-lg backdrop-saturate-125';
</script>

<template>
    <div class="contents" @pointermove="emit('poke')">
        <div
            class="video-controls-backdrop pointer-events-none absolute inset-0 z-10 bg-[linear-gradient(to_top_in_oklab,oklch(from_#000_l_c_h/0.6),oklch(from_#000_l_c_h/0.507)_25%,oklch(from_#000_l_c_h/0.3)_50%,oklch(from_#000_l_c_h/0.093)_75%,transparent)] bg-[length:100%_max(50%,240px)] bg-bottom bg-no-repeat transition-opacity duration-50 ease-out"
            :class="visible && started ? 'opacity-100' : 'invisible opacity-0'"
            aria-hidden="true"
        >
            <span
                v-if="narrow"
                class="absolute inset-x-0 top-0 h-[max(40%,160px)] bg-[linear-gradient(to_bottom_in_oklab,oklch(from_#000_l_c_h/0.55),oklch(from_#000_l_c_h/0.4647)_25%,oklch(from_#000_l_c_h/0.275)_50%,oklch(from_#000_l_c_h/0.0853)_75%,transparent)]"
                aria-hidden="true"
            />
        </div>
        <div
            class="video-controls-content video-controls text-shadow-[0_1px_0_#00000026] transition-[filter,opacity,scale,translate] duration-50 ease-out"
            :class="[
                narrow
                    ? 'contents'
                    : 'absolute inset-x-3 bottom-3 z-30 flex items-center rounded-full p-1 text-white',
                !started ? 'invisible opacity-0' : '',
                started && !visible
                    ? 'pointer-events-none translate-y-1 scale-95 opacity-0 [@media(pointer:fine)]:blur-sm [@media(pointer:fine)]:duration-150'
                    : '',
            ]"
        >
            <div v-if="!narrow" aria-hidden="true" :class="SURFACE_BG" />
            <div
                class="video-controls-primary video-controls-compact-primary"
                :class="
                    narrow
                        ? 'absolute inset-x-2 bottom-2 z-30 flex items-center rounded-full p-0.5 text-white transition-[filter,opacity,scale,translate] duration-50 ease-out ' +
                          (started && !visible
                              ? 'pointer-events-none translate-y-1 scale-95 opacity-0 [@media(pointer:fine)]:blur-sm [@media(pointer:fine)]:duration-150'
                              : '')
                        : 'contents'
                "
            >
                <div v-if="narrow" aria-hidden="true" :class="SURFACE_BG" />
                <skin-play-button />
                <skin-volume-control class="video-controls-volume-button ml-px" />
                <div
                    class="video-time-slider-group flex flex-1 items-center gap-2.5"
                    :class="[
                        narrow ? 'px-2' : 'px-3',
                        lt200
                            ? 'flex-none pr-0 pl-0 [&_.video-controls-time-slider]:hidden [&_.video-controls-current-time-value]:hidden [&_.video-controls-remaining-time-value]:hidden'
                            : '',
                        lt240 && !lt200 ? 'pr-[14px]' : '',
                        lt384 ? '[&_.video-controls-remaining-time-value]:hidden' : '',
                    ]"
                >
                    <skin-time-display part="current" />
                    <skin-time-slider
                        class="video-controls-time-slider"
                        :class="lt200 ? 'hidden' : 'min-w-0'"
                    />
                    <skin-time-display part="remaining" />
                </div>
                <skin-captions-button v-if="!narrow" />
                <skin-settings-menu
                    :tiny="lt240"
                    :class="narrow ? '' : 'ml-px'"
                    @open-change="emit('menu-open', $event)"
                />
            </div>
            <div
                class="video-controls-secondary video-controls-top-controls"
                :class="
                    narrow
                        ? 'absolute top-2 right-2 z-30 flex items-center gap-px rounded-full p-0.5 text-white transition-[filter,opacity,scale,translate] duration-50 ease-out ' +
                          (started && !visible
                              ? 'pointer-events-none -translate-y-1 scale-95 opacity-0 [@media(pointer:fine)]:blur-sm [@media(pointer:fine)]:duration-150'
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
