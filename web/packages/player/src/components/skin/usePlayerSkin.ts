// Shared player-skin helpers: store lookup, time formatting and
// the action wrappers the Vue controls call. Each control subscribes to the
// video-player store itself.
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import {
    type VideoPlayerStore,
    selectError,
    selectPlayback,
    selectPlaybackRate,
    selectTextTrack,
    selectTime,
    selectVolume,
} from '@videojs/html';

import type { RateSender } from '../../playback-rights';
import { captionsHidden } from '../../second-caption';

export type PlayerHost = HTMLElement & { readonly store: VideoPlayerStore };

export function findPlayerStore(root: ParentNode | null): VideoPlayerStore | null {
    const host = (
        typeof root === 'object' && root !== null
            ? (root as Element).closest?.('video-player')
            : null
    ) as PlayerHost | null;
    return guarded('usePlayerSkin.findPlayerStore:', () => host?.store ?? null, null);
}

// Drop the engine's error state for the player that owns `root`. The engine
// keeps a media error until dismissed: a new load after a failed one does not
// emit `emptied`, so the dialog would outlive the recovered playback.
export function dismissPlayerError(root: ParentNode | null): void {
    const store = findPlayerStore(root);
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    guarded(
        'usePlayerSkin.dismissPlayerError:',
        () => {
            selectError(store.state)?.dismissError();
        },
        undefined,
    );
}

function pad2(value: number): string {
    return String(value).padStart(2, '0');
}

interface BodyParts {
    guide: number;
    hours: number;
    minutes: number;
    secs: number;
}

function formatBody({ guide, hours, minutes, secs }: BodyParts): string {
    const showHours = hours > 0 || Math.floor(guide / 3600) > 0;
    const padMinutes = showHours || Math.floor(guide / 60) % 60 >= 10;
    if (showHours) {
        return `${hours}:${pad2(minutes)}:${pad2(secs)}`;
    }
    return `${padMinutes ? pad2(minutes) : minutes}:${pad2(secs)}`;
}

export function formatTime(seconds: number, guide: number): string {
    if (!Number.isFinite(seconds)) {
        return '0:00';
    }
    const total = Math.floor(Math.abs(seconds));
    const hours = Math.floor(total / 3600);
    const minutes = Math.floor((total % 3600) / 60);
    const secs = total % 60;
    const guideValue = Number.isFinite(guide) && guide > 0 ? guide : 0;
    const body = formatBody({ guide: guideValue, hours, minutes, secs });
    return `${seconds < 0 ? '-' : ''}${body}`;
}

export const SEEK_STEP = 10;
export const VOLUME_STEP = 0.05;

export function togglePausedAction(store: VideoPlayerStore | null): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    guarded(
        'usePlayerSkin.togglePausedAction:',
        () => {
            const playback = selectPlayback(store.state);
            if (!playback) {
                return;
            }
            if ((playback.paused && !playback.autoplaying) || playback.ended) {
                void playback.play()?.catch?.((error: unknown) => {
                    console.error('usePlayerSkin.togglePausedAction (promise):', error);
                });
            } else {
                playback.pause();
            }
        },
        undefined,
    );
}

export function toggleMutedAction(store: VideoPlayerStore | null): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    guarded(
        'usePlayerSkin.toggleMutedAction:',
        () => {
            const vol = selectVolume(store.state);
            if (!vol) {
                return;
            }
            vol.setMuted(!(vol.muted || vol.volume === 0));
        },
        undefined,
    );
}

export function seekByAction(store: VideoPlayerStore | null, seconds: number): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    guarded(
        'usePlayerSkin.seekByAction:',
        () => {
            const time = selectTime(store.state);
            if (!time) {
                return;
            }
            void time.seek(time.currentTime + seconds)?.catch?.((error: unknown) => {
                console.error('usePlayerSkin.seekByAction (promise):', error);
            });
        },
        undefined,
    );
}

export function seekToAction(store: VideoPlayerStore | null, seconds: number): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    guarded(
        'usePlayerSkin.seekToAction:',
        () => {
            const time = selectTime(store.state);
            if (!time) {
                return;
            }
            void time.seek(Math.max(0, seconds))?.catch?.((error: unknown) => {
                console.error('usePlayerSkin.seekToAction (promise):', error);
            });
        },
        undefined,
    );
}

export function setVolumeAction(store: VideoPlayerStore | null, value: number): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    guarded(
        'usePlayerSkin.setVolumeAction:',
        () => {
            const vol = selectVolume(store.state);
            if (!vol) {
                return;
            }
            vol.setVolume(Math.min(1, Math.max(0, value)));
        },
        undefined,
    );
}

export function setPlaybackRateAction(store: VideoPlayerStore | null, rate: number): void {
    if (!store) {
        return;
    }
    // Engine mid-rebuild.
    guarded(
        'usePlayerSkin.setPlaybackRateAction:',
        () => {
            selectPlaybackRate(store.state)?.setPlaybackRate(rate);
        },
        undefined,
    );
}

// The Speed row. A permitted viewer's pick is applied locally at once and sent
// as playback:rate, so the room takes the rate and sync keeps it. Viewers
// without playback rights never reach this (their row is hidden).
export function selectSpeedAction(
    store: VideoPlayerStore | null,
    rate: number,
    canControl: boolean,
    sendRate: RateSender | null,
): void {
    if (!canControl) {
        return;
    }
    setPlaybackRateAction(store, rate);
    sendRate?.(rate);
}

export function toggleSubtitlesAction(store: VideoPlayerStore | null): void {
    if (!store) {
        return;
    }
    captionsHidden.value = !captionsHidden.value;
    // Engine mid-rebuild.
    guarded(
        'usePlayerSkin.toggleSubtitlesAction:',
        () => {
            selectTextTrack(store.state)?.toggleSubtitles();
        },
        undefined,
    );
}
