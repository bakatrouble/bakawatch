// Top controls: cast, PiP and fullscreen buttons. Availability // hides or disables each button,
mirroring the packaged buttons.
<script setup lang="ts">
    import { selectPiP, selectRemotePlayback, type VideoPlayerStore } from '@videojs/html';
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import {
        documentPipActive,
        documentPipApi,
        exitDocumentPip,
        findVideoElement,
        toggleDocumentPip,
    } from '@/composables/documentPip';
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
    // Document PiP: the API exists and the host has a native video to move.
    const documentPipReady = ref(false);
    const pipOn = computed(() => isPip.value || documentPipActive.value);
    const pipShown = computed(() => pipSupported.value || documentPipReady.value);
    const castSupported = ref(false);
    const castActive = ref(false);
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
            const host = rootRef.value?.closest('video-player') ?? null;
            documentPipReady.value =
                documentPipApi() !== null && host !== null && findVideoElement(host) !== null;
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
        if (toggleDocumentPip(rootRef.value?.closest('video-player') ?? null)) {
            return;
        }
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
        // Move the player back into the page before Vue removes it.
        exitDocumentPip();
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
            <ui-button
                type="button"
                variant="ghost"
                size="icon"
                :aria-label="castActive ? 'Stop casting' : 'Start casting'"
                :aria-disabled="castSupported ? undefined : 'true'"
                :disabled="castSupported ? undefined : true"
                class="relative [&_svg]:size-full!"
                @click="promptCast"
            >
                <skin-icon
                    name="cast-enter"
                    class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150"
                    :class="castActive ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
                />
                <skin-icon
                    name="cast-exit"
                    class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150"
                    :class="castActive ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
                />
            </ui-button>
            <skin-tooltip :label="castActive ? 'Stop casting' : 'Start casting'" />
        </span>
        <span v-if="pipShown" class="group skin-anchor">
            <ui-button
                type="button"
                variant="ghost"
                size="icon"
                :aria-label="pipOn ? 'Exit picture-in-picture' : 'Enter picture-in-picture'"
                class="relative [&_svg]:size-full!"
                @click="togglePip"
            >
                <skin-icon
                    name="pip-enter"
                    class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150"
                    :class="pipOn ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
                />
                <skin-icon
                    name="pip-exit"
                    class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150"
                    :class="pipOn ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
                />
            </ui-button>
            <skin-tooltip
                :label="pipOn ? 'Exit picture-in-picture' : 'Enter picture-in-picture'"
                shortcut="I"
            />
        </span>
        <span v-if="fullscreenSupported" class="group skin-anchor">
            <ui-button
                type="button"
                variant="ghost"
                size="icon"
                :aria-label="isFullscreen ? 'Exit fullscreen' : 'Enter fullscreen'"
                class="relative [&_svg]:size-full!"
                @click="emit('toggle-fullscreen')"
            >
                <skin-icon
                    name="fullscreen-enter"
                    class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150"
                    :class="isFullscreen ? 'scale-0 opacity-0' : 'scale-100 opacity-100'"
                />
                <skin-icon
                    name="fullscreen-exit"
                    class="absolute inset-0 m-auto size-4.5 transition-[opacity,scale] duration-150"
                    :class="isFullscreen ? 'scale-100 opacity-100' : 'scale-0 opacity-0'"
                />
            </ui-button>
            <skin-tooltip
                :label="isFullscreen ? 'Exit fullscreen' : 'Enter fullscreen'"
                shortcut="F"
            />
        </span>
    </div>
</template>
