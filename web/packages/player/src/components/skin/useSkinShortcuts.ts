// Keyboard shortcuts for the player skin: play/pause, mute, seek, volume,
// speed, captions, picture in picture and fullscreen, each announcing itself
// and flashing the matching indicator.
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import {
    type VideoPlayerStore,
    selectPiP,
    selectPlayback,
    selectPlaybackRate,
    selectTextTrack,
    selectTime,
    selectVolume,
} from '@videojs/html';
import type { ComputedRef } from 'vue';

import { requestCaptionPick } from '../../caption-choices';
import { documentPipActive, toggleDocumentPip } from '../../composables/documentPip';
import type { SkinIndicatorState } from './SkinIndicator.vue';
import {
    VOLUME_STEP,
    formatTime,
    seekByAction,
    seekToAction,
    setPlaybackRateAction,
    setVolumeAction,
    toggleMutedAction,
    togglePausedAction,
    toggleSubtitlesAction,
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

// What a key press can trigger, grouped so the dispatch table stays small.
interface ShortcutActions {
    mute: () => void;
    pip: () => void;
    seekBy: (seconds: number) => void;
    seekPercent: (percent: number) => void;
    speed: (up: boolean) => void;
    toggleFullscreen: () => void;
    togglePaused: () => void;
    toggleSubtitles: () => void;
    volumeBy: (delta: number) => void;
}

type PlaybackRateState = NonNullable<ReturnType<typeof selectPlaybackRate>>;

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

function playbackFeedback(willPlay: boolean | undefined): SkinIndicatorState {
    return {
        icon: willPlay ? 'play' : 'pause',
        key: 0,
        kind: 'playback',
        label: willPlay ? 'Playing' : 'Paused',
        value: '',
    };
}

function rateFeedback(next: number): SkinIndicatorState {
    return {
        icon: 'speed',
        key: 0,
        kind: 'status',
        label: `Playback rate, ${next}×`,
        value: '',
    };
}

// A pause from the video or keyboard leaves only the notification on screen; the controls
// return on the next pointer movement.
function reportPause(options: SkinShortcutOptions, willPlay: boolean | undefined): void {
    if (!willPlay) {
        options.emit('hide-controls');
    }
    options.flash(playbackFeedback(willPlay));
}

// The next rate above (or below) the current one, undefined at either end.
function nextRateUp(rates: number[], current: number): number | undefined {
    const above = rates.filter((value) => value > current);
    return above.length > 0 ? Math.min(...above) : undefined;
}

function nextRateDown(rates: number[], current: number): number | undefined {
    const below = rates.filter((value) => value < current);
    return below.length > 0 ? Math.max(...below) : undefined;
}

function pickNextRate(rate: PlaybackRateState, up: boolean): number | undefined {
    const rates = [...rate.playbackRates];
    const current = rate.playbackRate;
    return up ? nextRateUp(rates, current) : nextRateDown(rates, current);
}

interface SpeedStepContext {
    announce: (message: string) => void;
    flash: (next: SkinIndicatorState) => void;
    store: VideoPlayerStore;
    up: boolean;
}

function applySpeedStep(context: SpeedStepContext): void {
    const { announce, flash, store, up } = context;
    const rate = selectPlaybackRate(store.state);
    const next = rate ? pickNextRate(rate, up) : undefined;
    if (!rate || next === undefined) {
        return;
    }
    setPlaybackRateAction(store, next);
    announce(`Playback rate, ${next}×`);
    flash(rateFeedback(next));
}

function applyDocumentPip(
    host: () => HTMLElement | null,
    announce: (message: string) => void,
): boolean {
    const wasActive = documentPipActive.value;
    if (!toggleDocumentPip(host())) {
        return false;
    }
    announce(wasActive ? 'Exit picture in picture' : 'Picture in picture');
    return true;
}

function applyVideoPip(store: VideoPlayerStore, announce: (message: string) => void): void {
    const pip = selectPiP(store.state);
    if (!pip) {
        return;
    }
    if (pip.isPictureInPicture) {
        announce('Exit picture in picture');
        void pip.exitPictureInPicture()?.catch?.((error: unknown) => {
            console.error('[skin-shortcuts] exiting picture in picture failed', error);
        });
        return;
    }
    announce('Picture in picture');
    void pip.requestPictureInPicture()?.catch?.((error: unknown) => {
        console.error('[skin-shortcuts] requesting picture in picture failed', error);
    });
}

function applyTransportKey(actions: ShortcutActions, key: string): boolean {
    if (key === ' ' || key === 'k') {
        actions.togglePaused();
    } else if (key === 'm') {
        actions.mute();
    } else if (key === 'f') {
        actions.toggleFullscreen();
    } else if (key === 'i') {
        actions.pip();
    } else {
        return false;
    }
    return true;
}

function applyPositionKey(actions: ShortcutActions, key: string): boolean {
    if (key >= '0' && key <= '9') {
        actions.seekPercent(Number(key) * 10);
    } else if (key === 'Home') {
        actions.seekPercent(0);
    } else if (key === 'End') {
        actions.seekPercent(100);
    } else {
        return false;
    }
    return true;
}

function applySeekKey(actions: ShortcutActions, key: string): boolean {
    if (key === 'ArrowRight' || key === 'l') {
        actions.seekBy(10);
    } else if (key === 'ArrowLeft' || key === 'j') {
        actions.seekBy(-10);
    } else if (key === 'ArrowUp') {
        actions.volumeBy(VOLUME_STEP);
    } else if (key === 'ArrowDown') {
        actions.volumeBy(-VOLUME_STEP);
    } else {
        return applyPositionKey(actions, key);
    }
    return true;
}

function applySettingsKey(actions: ShortcutActions, key: string): boolean {
    if (key === '>') {
        actions.speed(true);
    } else if (key === '<') {
        actions.speed(false);
    } else if (key === 'c') {
        actions.toggleSubtitles();
    } else {
        return false;
    }
    return true;
}

function dispatchShortcut(actions: ShortcutActions, key: string): boolean {
    if (applyTransportKey(actions, key)) {
        return true;
    }
    if (applySeekKey(actions, key)) {
        return true;
    }
    return applySettingsKey(actions, key);
}

export function useSkinShortcuts(options: SkinShortcutOptions) {
    const actions: ShortcutActions = {
        mute: (): void => {
            const store = options.store();
            if (!store) {
                return;
            }
            try {
                const vol = selectVolume(store.state);
                const willMute = !(vol?.muted || vol?.volume === 0);
                toggleMutedAction(store);
                options.announce(
                    willMute ? 'Muted' : `Volume ${Math.round((vol?.volume ?? 1) * 100)}`,
                );
                options.flash({
                    icon: `volume-${options.volumeLevel(vol?.volume ?? 1, willMute)}`,
                    key: 0,
                    kind: 'volume',
                    label: willMute ? 'Muted' : 'Volume',
                    value: willMute ? '' : `${Math.round((vol?.volume ?? 1) * 100)}`,
                });
            } catch (error) {
                console.error('[skin-shortcuts] player action failed', error);
            }
        },

        pip: (): void => {
            if (applyDocumentPip(options.host, options.announce)) {
                return;
            }
            const store = options.store();
            if (!store) {
                return;
            }
            guarded(
                '[skin-shortcuts] player action failed',
                () => applyVideoPip(store, options.announce),
                undefined,
            );
        },

        seekBy: (seconds: number): void => {
            const store = options.store();
            if (!store || !options.canControl.value) {
                return;
            }
            seekByAction(store, seconds);
            try {
                const time = selectTime(store.state);
                const target = (time?.currentTime ?? 0) + seconds;
                options.announce(`Seeked to ${formatTime(target, time?.duration ?? 0)}`);
            } catch (error) {
                console.error('[skin-shortcuts] player action failed', error);
            }
            options.flash({
                icon: 'chevron',
                key: 0,
                kind: 'seek',
                label:
                    seconds < 0
                        ? `Seek backward ${Math.abs(seconds)} seconds`
                        : `Seek forward ${seconds} seconds`,
                value: `${Math.abs(seconds)}`,
            });
        },

        seekPercent: (percent: number): void => {
            const store = options.store();
            // Guests cannot seek: the digit and Home/End keys are no-ops for them, as seekBy is.
            if (!store || !options.canControl.value) {
                return;
            }
            try {
                const time = selectTime(store.state);
                const duration = time?.duration ?? 0;
                if (duration > 0) {
                    seekToAction(store, (percent / 100) * duration);
                    options.announce(
                        `Seeked to ${formatTime((percent / 100) * duration, duration)}`,
                    );
                }
            } catch (error) {
                console.error('[skin-shortcuts] player action failed', error);
            }
        },

        speed: (up: boolean): void => {
            const store = options.store();
            if (!store || !options.canControl.value) {
                return;
            }
            guarded(
                '[skin-shortcuts] player action failed',
                () =>
                    applySpeedStep({ announce: options.announce, flash: options.flash, store, up }),
                undefined,
            );
        },

        toggleFullscreen: (): void => options.emit('toggle-fullscreen'),

        togglePaused: (): void => {
            const store = options.store();
            if (!store || !options.canControl.value) {
                return;
            }
            try {
                const playback = selectPlayback(store.state);
                const willPlay = (playback?.paused && !playback?.autoplaying) || playback?.ended;
                togglePausedAction(store);
                options.announce(willPlay ? 'Playing' : 'Paused');
                reportPause(options, willPlay);
            } catch (error) {
                console.error('[skin-shortcuts] player action failed', error);
            }
        },

        toggleSubtitles: (): void => {
            const store = options.store();
            const showing = store
                ? (selectTextTrack(store.state)?.subtitlesShowing ?? false)
                : false;
            toggleSubtitlesAction(store);
            requestCaptionPick(showing ? { kind: 'off' } : { kind: 'on' });
            options.announce('Captions');
        },

        volumeBy: (delta: number): void => {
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
                    icon: `volume-${options.volumeLevel(next, false)}`,
                    key: 0,
                    kind: 'volume',
                    label: 'Volume',
                    value: `${Math.round(next * 100)}`,
                });
            } catch (error) {
                console.error('[skin-shortcuts] player action failed', error);
            }
        },
    };

    function onKeyDown(event: KeyboardEvent): void {
        if (isEditable(event.target) || event.ctrlKey || event.metaKey || event.altKey) {
            return;
        }
        if (!dispatchShortcut(actions, event.key)) {
            return;
        }
        event.preventDefault();
        event.stopPropagation();
        options.emit('poke');
    }

    return {
        doSeekStep: actions.seekBy,
        doToggleFullscreen: actions.toggleFullscreen,
        doTogglePaused: actions.togglePaused,
        onKeyDown,
    };
}
