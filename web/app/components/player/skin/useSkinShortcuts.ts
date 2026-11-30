// Keyboard shortcuts for the player skin: play/pause, mute, seek, volume,
// speed, captions, picture in picture and fullscreen, each announcing itself
// and flashing the matching indicator.
import {
    selectPiP,
    selectPlayback,
    selectPlaybackRate,
    selectTextTrack,
    selectTime,
    selectVolume,
    type VideoPlayerStore,
} from '@videojs/html';
import type { ComputedRef } from 'vue';
import { documentPipActive, toggleDocumentPip } from '@/composables/documentPip';
import { requestCaptionPick } from '../../../player/caption-choices';
import type { SkinIndicatorState } from './SkinIndicator.vue';
import {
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
import type { SkinFeedbackEmits } from './useSkinFeedback';

interface SkinShortcutOptions {
    store: () => VideoPlayerStore | null;
    /** The <video-player> host, which the document PiP window takes over. */
    host: () => HTMLElement | null;
    canControl: ComputedRef<boolean>;
    announce: (message: string) => void;
    flash: (next: SkinIndicatorState) => void;
    volumeLevel: (volume: number, muted: boolean) => 'off' | 'low' | 'high';
    emit: SkinFeedbackEmits;
}

export function useSkinShortcuts(options: SkinShortcutOptions) {
    function doTogglePaused(): void {
        const store = options.store();
        if (!store || !options.canControl.value) {
            return;
        }
        try {
            const playback = selectPlayback(store.state);
            const willPlay = (playback?.paused && !playback?.autoplaying) || playback?.ended;
            togglePausedAction(store);
            options.announce(willPlay ? 'Playing' : 'Paused');
            // A pause from the video or keyboard leaves only the notification on screen; the controls
            // return on the next pointer movement.
            if (!willPlay) {
                options.emit('hide-controls');
            }
            options.flash({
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
        const store = options.store();
        if (!store) {
            return;
        }
        try {
            const vol = selectVolume(store.state);
            const willMute = !(vol?.muted || vol?.volume === 0);
            toggleMutedAction(store);
            options.announce(willMute ? 'Muted' : `Volume ${Math.round((vol?.volume ?? 1) * 100)}`);
            options.flash({
                kind: 'volume',
                icon: `volume-${options.volumeLevel(vol?.volume ?? 1, willMute)}`,
                label: willMute ? 'Muted' : 'Volume',
                value: willMute ? '' : `${Math.round((vol?.volume ?? 1) * 100)}`,
                key: 0,
            });
        } catch {
            // Engine mid-rebuild.
        }
    }

    function doSeekStep(seconds: number): void {
        const store = options.store();
        if (!store || !options.canControl.value) {
            return;
        }
        seekByAction(store, seconds);
        try {
            const time = selectTime(store.state);
            const target = (time?.currentTime ?? 0) + seconds;
            options.announce(`Seeked to ${formatTime(target, time?.duration ?? 0)}`);
        } catch {
            // Engine mid-rebuild.
        }
        options.flash({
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
        const store = options.store();
        if (!store) {
            return;
        }
        try {
            const vol = selectVolume(store.state);
            const next = Math.min(1, Math.max(0, (vol?.volume ?? 1) + delta));
            setVolumeAction(store, next);
            options.announce(`Volume ${Math.round(next * 100)}`);
            options.flash({
                kind: 'volume',
                icon: `volume-${options.volumeLevel(next, false)}`,
                label: 'Volume',
                value: `${Math.round(next * 100)}`,
                key: 0,
            });
        } catch {
            // Engine mid-rebuild.
        }
    }

    function doSpeedStep(up: boolean): void {
        const store = options.store();
        if (!store || !options.canControl.value) {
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
                options.announce(`Playback rate, ${next}×`);
                options.flash({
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
        const store = options.store();
        if (!store) {
            return;
        }
        try {
            const time = selectTime(store.state);
            const duration = time?.duration ?? 0;
            if (duration > 0) {
                seekToAction(store, (percent / 100) * duration);
                options.announce(`Seeked to ${formatTime((percent / 100) * duration, duration)}`);
            }
        } catch {
            // Engine mid-rebuild.
        }
    }

    function doToggleFullscreen(): void {
        options.emit('toggle-fullscreen');
    }

    function doTogglePip(): void {
        const wasInDocumentPip = documentPipActive.value;
        if (toggleDocumentPip(options.host())) {
            options.announce(wasInDocumentPip ? 'Exit picture in picture' : 'Picture in picture');
            return;
        }
        const store = options.store();
        if (!store) {
            return;
        }
        try {
            const pip = selectPiP(store.state);
            if (!pip) {
                return;
            }
            if (pip.isPictureInPicture) {
                options.announce('Exit picture in picture');
                void pip.exitPictureInPicture()?.catch?.(() => {});
            } else {
                options.announce('Picture in picture');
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
            const store = options.store();
            const showing = store
                ? (selectTextTrack(store.state)?.subtitlesShowing ?? false)
                : false;
            toggleSubtitlesAction(store);
            requestCaptionPick(showing ? { kind: 'off' } : { kind: 'on' });
            options.announce('Captions');
        } else if (key === 'i') {
            doTogglePip();
        } else {
            handled = false;
        }
        if (handled) {
            event.preventDefault();
            event.stopPropagation();
            options.emit('poke');
        }
    }

    return { doTogglePaused, doSeekStep, doToggleFullscreen, onKeyDown };
}
