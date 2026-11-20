// Top controls: cast, airplay, PiP and fullscreen buttons. Availability // hides or disables each
button, mirroring the packaged buttons.
<script setup lang="ts">
    import { selectPiP, selectRemotePlayback, type VideoPlayerStore } from '@videojs/html';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import SkinIcon from './SkinIcon';
    import SkinTooltip from './SkinTooltip.vue';
    import { findPlayerStore } from './usePlayerSkin';

    withDefaults(
        defineProps<{
            isFullscreen: boolean;
            fullscreenSupported: boolean;
        }>(),
        { isFullscreen: false, fullscreenSupported: false },
    );
    const emit = defineEmits<(e: 'toggle-fullscreen') => void>();

    const rootRef = ref<HTMLDivElement | null>(null);
    let store: VideoPlayerStore | null = null;
    const isPip = ref(false);
    const pipSupported = ref(false);
    const castSupported = ref(false);
    const castActive = ref(false);
    const airplaySupported = ref(false);
    const isChrome = ref(false);
    let unsubscribe: (() => void) | null = null;

    function refresh(): void {
        if (!store) {
            return;
        }
        try {
            const pip = selectPiP(store.state);
            isPip.value = pip?.isPictureInPicture ?? false;
            pipSupported.value = pip?.pictureInPictureAvailability === 'available';
            const remote = selectRemotePlayback(store.state);
            castSupported.value = remote?.remotePlaybackAvailability === 'available';
            castActive.value =
                remote?.remotePlaybackState === 'connected' ||
                remote?.remotePlaybackState === 'connecting';
        } catch {
            // Engine mid-rebuild.
        }
    }

    function togglePip(): void {
        if (!store) {
            return;
        }
        try {
            const pip = selectPiP(store.state);
            if (!pip) {
                return;
            }
            if (pip.isPictureInPicture) {
                void pip.exitPictureInPicture()?.catch?.(() => {});
            } else {
                void pip.requestPictureInPicture()?.catch?.(() => {});
            }
        } catch {
            // Engine mid-rebuild.
        }
    }

    function promptCast(): void {
        if (!store) {
            return;
        }
        try {
            const remote = selectRemotePlayback(store.state);
            void remote?.promptRemotePlayback()?.catch?.(() => {});
        } catch {
            // Engine mid-rebuild.
        }
    }

    onMounted(() => {
        store = findPlayerStore(rootRef.value);
        try {
            isChrome.value = typeof (globalThis as Record<string, unknown>).chrome !== 'undefined';
        } catch {
            isChrome.value = false;
        }
        try {
            const video = document.querySelector('video');
            airplaySupported.value =
                typeof (video as unknown as Record<string, unknown>)
                    ?.webkitShowPlaybackTargetPicker === 'function';
        } catch {
            airplaySupported.value = false;
        }
        if (store) {
            try {
                unsubscribe = store.subscribe(refresh);
            } catch {
                unsubscribe = null;
            }
        }
        refresh();
    });

    onBeforeUnmount(() => {
        try {
            unsubscribe?.();
        } catch {
            // Already torn down.
        }
        unsubscribe = null;
    });
</script>

<template>
    <div ref="rootRef" class="video-controls-top-controls contents">
        <span v-if="isChrome" class="group relative inline-flex">
            <button
                type="button"
                :aria-label="castActive ? 'Stop casting' : 'Start casting'"
                :aria-disabled="castSupported ? undefined : 'true'"
                :disabled="castSupported ? undefined : true"
                class="media-button media-cast-button grid h-9 w-9 shrink-0 touch-manipulation place-items-center rounded-[99px] border-0 bg-transparent p-0 text-inherit outline-2 outline-transparent -outline-offset-2 transition-[background-color,color,outline-offset,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)] select-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white active:scale-[0.97]"
                :class="
                    castSupported
                        ? 'cursor-pointer hover:bg-[#ffffff1a] hover:text-current'
                        : 'cursor-not-allowed opacity-50'
                "
                @click="promptCast"
            >
                <skin-icon
                    name="cast-enter"
                    class="col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150"
                    :class="castActive ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
                />
                <skin-icon
                    name="cast-exit"
                    class="col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150"
                    :class="castActive ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
                />
            </button>
            <skin-tooltip :label="castActive ? 'Stop casting' : 'Start casting'" />
        </span>
        <span v-if="pipSupported" class="group relative inline-flex">
            <button
                type="button"
                :aria-label="isPip ? 'Exit picture-in-picture' : 'Enter picture-in-picture'"
                class="media-button media-pip-button grid h-9 w-9 shrink-0 cursor-pointer touch-manipulation place-items-center rounded-[99px] border-0 bg-transparent p-0 text-inherit outline-2 outline-transparent -outline-offset-2 transition-[background-color,color,outline-offset,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)] select-none hover:bg-[#ffffff1a] hover:text-current focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white active:scale-[0.97]"
                @click="togglePip"
            >
                <skin-icon
                    name="pip-enter"
                    class="col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150"
                    :class="isPip ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
                />
                <skin-icon
                    name="pip-exit"
                    class="col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150"
                    :class="isPip ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
                />
            </button>
            <skin-tooltip
                :label="isPip ? 'Exit picture-in-picture' : 'Enter picture-in-picture'"
                shortcut="I"
            />
        </span>
        <span v-if="fullscreenSupported" class="group relative inline-flex">
            <button
                type="button"
                :aria-label="isFullscreen ? 'Exit fullscreen' : 'Enter fullscreen'"
                class="media-button media-fullscreen-button grid h-9 w-9 shrink-0 cursor-pointer touch-manipulation place-items-center rounded-[99px] border-0 bg-transparent p-0 text-inherit outline-2 outline-transparent -outline-offset-2 transition-[background-color,color,outline-offset,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)] select-none hover:bg-[#ffffff1a] hover:text-current focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white active:scale-[0.97]"
                @click="emit('toggle-fullscreen')"
            >
                <skin-icon
                    name="fullscreen-enter"
                    class="col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150"
                    :class="isFullscreen ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
                />
                <skin-icon
                    name="fullscreen-exit"
                    class="col-start-1 row-start-1 block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-[opacity,scale] duration-150"
                    :class="isFullscreen ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
                />
            </button>
            <skin-tooltip
                :label="isFullscreen ? 'Exit fullscreen' : 'Enter fullscreen'"
                shortcut="F"
            />
        </span>
    </div>
</template>
