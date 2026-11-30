// Hotkeys, tap/double-tap gestures, the status announcer and transient // feedback indicators.
Behaviour mirrors the packaged hotkey, gesture and // indicator elements; visuals use Tailwind only.
<script setup lang="ts">
    import type { VideoPlayerStore } from '@videojs/html';
    import { useEventListener } from '@vueuse/core';
    import { onMounted, ref } from 'vue';
    import { usePlaybackRights } from '../../../player/playback-rights';
    import SkinIndicator from './SkinIndicator.vue';
    import { findPlayerStore } from './usePlayerSkin';
    import { type SkinFeedbackEmits, useSkinFeedback } from './useSkinFeedback';
    import { useSkinGestures } from './useSkinGestures';
    import { useSkinShortcuts } from './useSkinShortcuts';

    const emit = defineEmits<SkinFeedbackEmits>();

    const rootRef = ref<HTMLDivElement | null>(null);
    const canControl = usePlaybackRights();
    let store: VideoPlayerStore | null = null;
    // The feedback root is display: contents and a sibling of the video, so pointer input is
    // taken from the skin root, which contains the video and the controls.
    const surface = (): HTMLElement | null => rootRef.value?.parentElement ?? null;

    const { announceMessage, indicator, announce, flash, volumeLevel } = useSkinFeedback();
    const shortcuts = useSkinShortcuts({
        store: () => store,
        host: () => rootRef.value?.closest('video-player') ?? null,
        canControl,
        announce,
        flash,
        volumeLevel,
        emit,
    });
    const gestures = useSkinGestures({
        surface,
        togglePaused: shortcuts.doTogglePaused,
        seekStep: shortcuts.doSeekStep,
        toggleFullscreen: shortcuts.doToggleFullscreen,
        emit,
    });

    // Same targets as the previous addEventListener calls; removed on unmount
    // by the composable.
    useEventListener(window, 'keydown', shortcuts.onKeyDown);
    useEventListener(surface, 'pointerdown', gestures.onPointerDown);
    useEventListener(surface, 'pointerup', gestures.onPointerUp);

    onMounted(() => {
        store = findPlayerStore(rootRef.value);
    });
</script>

<template>
    <div ref="rootRef" class="contents">
        <div class="sr-only" role="status" aria-live="polite" aria-atomic="true">
            {{ announceMessage }}
        </div>
        <skin-indicator :indicator="indicator" />
    </div>
</template>
