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
    <div ref="rootRef" class="contents">
        <span v-if="isChrome" class="group skin-anchor">
            <button
                type="button"
                :aria-label="castActive ? 'Stop casting' : 'Start casting'"
                :aria-disabled="castSupported ? undefined : 'true'"
                :disabled="castSupported ? undefined : true"
                class="skin-ctrl-btn bg-transparent text-inherit"
                :class="
                    castSupported
                        ? 'cursor-pointer hover:bg-skin-surface-hover hover:text-current'
                        : 'cursor-not-allowed opacity-50'
                "
                @click="promptCast"
            >
                <skin-icon
                    name="cast-enter"
                    class="skin-btn-icon"
                    :class="castActive ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
                />
                <skin-icon
                    name="cast-exit"
                    class="skin-btn-icon"
                    :class="castActive ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
                />
            </button>
            <skin-tooltip :label="castActive ? 'Stop casting' : 'Start casting'" />
        </span>
        <span v-if="pipSupported" class="group skin-anchor">
            <button
                type="button"
                :aria-label="isPip ? 'Exit picture-in-picture' : 'Enter picture-in-picture'"
                class="skin-top-controls-button skin-ctrl-btn"
                @click="togglePip"
            >
                <skin-icon
                    name="pip-enter"
                    class="skin-btn-icon"
                    :class="isPip ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
                />
                <skin-icon
                    name="pip-exit"
                    class="skin-btn-icon"
                    :class="isPip ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
                />
            </button>
            <skin-tooltip
                :label="isPip ? 'Exit picture-in-picture' : 'Enter picture-in-picture'"
                shortcut="I"
            />
        </span>
        <span v-if="fullscreenSupported" class="group skin-anchor">
            <button
                type="button"
                :aria-label="isFullscreen ? 'Exit fullscreen' : 'Enter fullscreen'"
                class="skin-top-controls-button skin-ctrl-btn"
                @click="emit('toggle-fullscreen')"
            >
                <skin-icon
                    name="fullscreen-enter"
                    class="skin-btn-icon"
                    :class="isFullscreen ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
                />
                <skin-icon
                    name="fullscreen-exit"
                    class="skin-btn-icon"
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

<style scoped>
    @reference "../../../style.css";

    .skin-top-controls-button {
        @apply cursor-pointer bg-transparent text-inherit hover:bg-skin-surface-hover hover:text-current;
    }
</style>
