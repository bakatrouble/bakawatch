// Hotkeys, tap/double-tap gestures, the status announcer and transient // feedback indicators.
Behaviour mirrors the packaged hotkey, gesture and // indicator elements; visuals use Tailwind only.
<script setup lang="ts">
    import {
        selectPiP,
        selectPlayback,
        selectPlaybackRate,
        selectTextTrack,
        selectTime,
        selectVolume,
        type VideoPlayerStore,
    } from '@videojs/html';
    import { useEventListener } from '@vueuse/core';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import { requestCaptionPick } from '../../../player/caption-choices';
    import { usePlaybackRights } from '../../../player/playback-rights';
    import SkinIcon from './SkinIcon';
    import SkinIndicator from './SkinIndicator.vue';
    import {
        findPlayerStore,
        formatTime,
        seekByAction,
        seekToAction,
        setPlaybackRateAction,
        setVolumeAction,
        toggleMutedAction,
        togglePausedAction,
        toggleSubtitlesAction,
        VOLUME_STEP,
    } from './usePlayerSkin';

    const emit = defineEmits<{
        (e: 'poke'): void;
        (e: 'toggle-controls'): void;
        (e: 'hide-controls'): void;
        (e: 'toggle-fullscreen'): void;
    }>();

    const rootRef = ref<HTMLDivElement | null>(null);
    const canControl = usePlaybackRights();
    let store: VideoPlayerStore | null = null;
    const announceMessage = ref('');
    const indicator = ref<null | {
        kind: 'volume' | 'status' | 'seek' | 'playback';
        icon: string;
        label: string;
        value: string;
        key: number;
    }>(null);
    let indicatorTimer: number | null = null;
    // Two clicks this close together are a double click (fullscreen).
    const DOUBLE_CLICK_MS = 350;
    let pendingClick: number | null = null;
    let lastTapAt = 0;
    let lastTapX = 0;
    let downAt = 0;
    let downX = 0;
    let downY = 0;
    let downPointerType = '';
    let announceTimer: number | null = null;

    function announce(message: string): void {
        announceMessage.value = '';
        if (announceTimer !== null) {
            window.clearTimeout(announceTimer);
        }
        announceTimer = window.setTimeout(() => {
            announceMessage.value = message;
            announceTimer = null;
        }, 30);
    }

    function flash(next: NonNullable<typeof indicator.value>): void {
        indicator.value = { ...next, key: Date.now() };
        if (indicatorTimer !== null) {
            window.clearTimeout(indicatorTimer);
        }
        indicatorTimer = window.setTimeout(() => {
            indicator.value = null;
            indicatorTimer = null;
        }, 1000);
    }

    function volumeLevel(volume: number, muted: boolean): 'off' | 'low' | 'high' {
        if (muted || volume === 0) {
            return 'off';
        }
        return volume < 0.5 ? 'low' : 'high';
    }

    function doTogglePaused(): void {
        if (!store || !canControl.value) {
            return;
        }
        try {
            const playback = selectPlayback(store.state);
            const willPlay = (playback?.paused && !playback?.autoplaying) || playback?.ended;
            togglePausedAction(store);
            announce(willPlay ? 'Playing' : 'Paused');
            // A pause from the video or keyboard leaves only the notification on screen; the controls
            // return on the next pointer movement.
            if (!willPlay) {
                emit('hide-controls');
            }
            flash({
                kind: 'playback',
                icon: willPlay ? 'play' : 'pause',
                label: willPlay ? 'Playing' : 'Paused',
                value: '',
                key: 0,
            });
        } catch {
            // Engine mid-rebuild.
        }
    }

    function doToggleMuted(): void {
        if (!store) {
            return;
        }
        try {
            const vol = selectVolume(store.state);
            const willMute = !(vol?.muted || vol?.volume === 0);
            toggleMutedAction(store);
            announce(willMute ? 'Muted' : `Volume ${Math.round((vol?.volume ?? 1) * 100)}`);
            flash({
                kind: 'volume',
                icon: `volume-${volumeLevel(vol?.volume ?? 1, willMute)}`,
                label: willMute ? 'Muted' : 'Volume',
                value: willMute ? '' : `${Math.round((vol?.volume ?? 1) * 100)}`,
                key: 0,
            });
        } catch {
            // Engine mid-rebuild.
        }
    }

    function doSeekStep(seconds: number): void {
        if (!store || !canControl.value) {
            return;
        }
        seekByAction(store, seconds);
        try {
            const time = selectTime(store.state);
            const target = (time?.currentTime ?? 0) + seconds;
            announce(`Seeked to ${formatTime(target, time?.duration ?? 0)}`);
        } catch {
            // Engine mid-rebuild.
        }
        flash({
            kind: 'seek',
            icon: 'chevron',
            label:
                seconds < 0
                    ? `Seek backward ${Math.abs(seconds)} seconds`
                    : `Seek forward ${seconds} seconds`,
            value: `${Math.abs(seconds)}`,
            key: 0,
        });
    }

    function doVolumeStep(delta: number): void {
        if (!store) {
            return;
        }
        try {
            const vol = selectVolume(store.state);
            const next = Math.min(1, Math.max(0, (vol?.volume ?? 1) + delta));
            setVolumeAction(store, next);
            announce(`Volume ${Math.round(next * 100)}`);
            flash({
                kind: 'volume',
                icon: `volume-${volumeLevel(next, false)}`,
                label: 'Volume',
                value: `${Math.round(next * 100)}`,
                key: 0,
            });
        } catch {
            // Engine mid-rebuild.
        }
    }

    function doSpeedStep(up: boolean): void {
        if (!store || !canControl.value) {
            return;
        }
        try {
            const rate = selectPlaybackRate(store.state);
            if (!rate) {
                return;
            }
            const rates = [...rate.playbackRates].sort((a, b) => a - b);
            const current = rate.playbackRate;
            const next = up
                ? rates.find((r) => r > current)
                : [...rates].reverse().find((r) => r < current);
            if (next !== undefined) {
                setPlaybackRateAction(store, next);
                announce(`Playback rate, ${next}×`);
                flash({
                    kind: 'status',
                    icon: 'speed',
                    label: `Playback rate, ${next}×`,
                    value: '',
                    key: 0,
                });
            }
        } catch {
            // Engine mid-rebuild.
        }
    }

    function doSeekPercent(percent: number): void {
        if (!store) {
            return;
        }
        try {
            const time = selectTime(store.state);
            const duration = time?.duration ?? 0;
            if (duration > 0) {
                seekToAction(store, (percent / 100) * duration);
                announce(`Seeked to ${formatTime((percent / 100) * duration, duration)}`);
            }
        } catch {
            // Engine mid-rebuild.
        }
    }

    function doToggleFullscreen(): void {
        emit('toggle-fullscreen');
    }

    function doTogglePip(): void {
        if (!store) {
            return;
        }
        try {
            const pip = selectPiP(store.state);
            if (!pip) {
                return;
            }
            if (pip.isPictureInPicture) {
                announce('Exit picture in picture');
                void pip.exitPictureInPicture()?.catch?.(() => {});
            } else {
                announce('Picture in picture');
                void pip.requestPictureInPicture()?.catch?.(() => {});
            }
        } catch {
            // Engine mid-rebuild.
        }
    }

    function isEditable(target: EventTarget | null): boolean {
        if (!(target instanceof HTMLElement)) {
            return false;
        }
        const tag = target.tagName;
        return (
            tag === 'INPUT' ||
            tag === 'TEXTAREA' ||
            tag === 'SELECT' ||
            target.isContentEditable ||
            // Sliders, radio groups and dialogs take their own keys (arrows, space).
            target.closest('[role="dialog"], [role="slider"], [role="radiogroup"]') !== null
        );
    }

    function onKeyDown(event: KeyboardEvent): void {
        if (isEditable(event.target) || event.ctrlKey || event.metaKey || event.altKey) {
            return;
        }
        const key = event.key;
        let handled = true;
        if (key === ' ' || key === 'k') {
            doTogglePaused();
        } else if (key === 'm') {
            doToggleMuted();
        } else if (key === 'ArrowRight') {
            doSeekStep(10);
        } else if (key === 'ArrowLeft') {
            doSeekStep(-10);
        } else if (key === 'l') {
            doSeekStep(10);
        } else if (key === 'j') {
            doSeekStep(-10);
        } else if (key === 'ArrowUp') {
            doVolumeStep(VOLUME_STEP);
        } else if (key === 'ArrowDown') {
            doVolumeStep(-VOLUME_STEP);
        } else if (key >= '0' && key <= '9') {
            doSeekPercent(Number(key) * 10);
        } else if (key === 'Home') {
            doSeekPercent(0);
        } else if (key === 'End') {
            doSeekPercent(100);
        } else if (key === '>') {
            doSpeedStep(true);
        } else if (key === '<') {
            doSpeedStep(false);
        } else if (key === 'f') {
            doToggleFullscreen();
        } else if (key === 'c') {
            const showing = store
                ? (selectTextTrack(store.state)?.subtitlesShowing ?? false)
                : false;
            toggleSubtitlesAction(store);
            requestCaptionPick(showing ? { kind: 'off' } : { kind: 'on' });
            announce('Captions');
        } else if (key === 'i') {
            doTogglePip();
        } else {
            handled = false;
        }
        if (handled) {
            event.preventDefault();
            event.stopPropagation();
            emit('poke');
        }
    }

    function regionOf(clientX: number, rect: DOMRect): 'left' | 'center' | 'right' {
        const frac = (clientX - rect.left) / rect.width;
        if (frac < 1 / 3) {
            return 'left';
        }
        if (frac > 2 / 3) {
            return 'right';
        }
        return 'center';
    }

    function onPointerDown(event: PointerEvent): void {
        downAt = Date.now();
        downX = event.clientX;
        downY = event.clientY;
        downPointerType = event.pointerType;
    }

    function onPointerUp(event: PointerEvent): void {
        // Only the primary button (left mouse, touch, pen contact) acts; a right or middle
        // click does not toggle playback.
        if (event.button !== 0) {
            return;
        }
        const dt = Date.now() - downAt;
        const moved = Math.hypot(event.clientX - downX, event.clientY - downY);
        if (dt > 250 || moved > 12) {
            return;
        }
        // The feedback root is display: contents and a sibling of the video, so pointer input is
        // taken from the skin root, which contains the video and the controls.
        const surface = rootRef.value?.parentElement ?? null;
        if (!surface) {
            return;
        }
        const rect = surface.getBoundingClientRect();
        const region = regionOf(event.clientX, rect);
        const now = Date.now();
        const isDouble =
            now - lastTapAt < DOUBLE_CLICK_MS && Math.abs(event.clientX - lastTapX) < 40;
        lastTapAt = now;
        lastTapX = event.clientX;
        if (downPointerType === 'mouse') {
            // Only the click layer over the video acts. A double click enters fullscreen and
            // does not toggle playback a second time; a single click toggles playback.
            if ((event.target as Element | null)?.hasAttribute?.('data-click-layer')) {
                // A single click acts only once the double-click window has passed, so a double
                // click cancels both clicks.
                if (pendingClick !== null) {
                    window.clearTimeout(pendingClick);
                    pendingClick = null;
                }
                if (isDouble) {
                    doToggleFullscreen();
                } else {
                    pendingClick = window.setTimeout(() => {
                        pendingClick = null;
                        doTogglePaused();
                    }, DOUBLE_CLICK_MS);
                }
            }
            return;
        }
        if (isDouble) {
            if (region === 'left') {
                doSeekStep(-10);
            } else if (region === 'right') {
                doSeekStep(10);
            } else {
                doToggleFullscreen();
            }
        } else {
            emit('toggle-controls');
        }
    }

    // The feedback root is display: contents and a sibling of the video, so pointer input is
    // taken from the skin root, which contains the video and the controls.
    // Same targets as the previous addEventListener calls; removed on unmount
    // by the composable.
    useEventListener(window, 'keydown', onKeyDown);
    useEventListener(() => rootRef.value?.parentElement ?? null, 'pointerdown', onPointerDown);
    useEventListener(() => rootRef.value?.parentElement ?? null, 'pointerup', onPointerUp);

    onMounted(() => {
        store = findPlayerStore(rootRef.value);
    });

    onBeforeUnmount(() => {
        if (pendingClick !== null) {
            window.clearTimeout(pendingClick);
            pendingClick = null;
        }
        if (indicatorTimer !== null) {
            window.clearTimeout(indicatorTimer);
        }
        if (announceTimer !== null) {
            window.clearTimeout(announceTimer);
        }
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
