// Shared player-skin helpers: store lookup, time formatting and
// the action wrappers the Vue controls call. Each control subscribes to the
// video-player store itself.
import {
    selectError,
    selectPlayback,
    selectPlaybackRate,
    selectTextTrack,
    selectTime,
    selectVolume,
    type VideoPlayerStore,
} from '@videojs/html';
import type { RateSender } from '../../../player/playback-rights';

export type PlayerHost = HTMLElement & { readonly store: VideoPlayerStore };

export function findPlayerStore(root: ParentNode | null): VideoPlayerStore | null {
    const host = (
        typeof root === 'object' && root !== null
            ? (root as Element).closest?.('video-player')
            : null
    ) as PlayerHost | null;
    try {
        return host?.store ?? null;
    } catch {
        return null;
    }
}

// Drop the engine's error state for the player that owns `root`. The engine
// keeps a media error until dismissed: a new load after a failed one does not
// emit `emptied`, so the dialog would outlive the recovered playback.
export function dismissPlayerError(root: ParentNode | null): void {
    const store = findPlayerStore(root);
    if (!store) {
        return;
    }
    try {
        selectError(store.state)?.dismissError();
    } catch {
        // Engine mid-rebuild.
    }
}

export function formatTime(seconds: number, guide: number): string {
    if (!Number.isFinite(seconds)) {
        return '0:00';
    }
    const total = Math.floor(Math.abs(seconds));
    const hours = Math.floor(total / 3600);
    const minutes = Math.floor((total % 3600) / 60);
    const secs = total % 60;
    const g = Number.isFinite(guide) && guide > 0 ? guide : 0;
    const showHours = hours > 0 || Math.floor(g / 3600) > 0;
    const padMinutes = showHours || Math.floor(g / 60) % 60 >= 10;
    const two = (n: number): string => String(n).padStart(2, '0');
    const body = showHours
        ? `${hours}:${two(minutes)}:${two(secs)}`
        : `${padMinutes ? two(minutes) : minutes}:${two(secs)}`;
    return `${seconds < 0 ? '-' : ''}${body}`;
}

export const SEEK_STEP = 10;
export const VOLUME_STEP = 0.05;

export function togglePausedAction(store: VideoPlayerStore | null): void {
    if (!store) {
        return;
    }
    try {
        const playback = selectPlayback(store.state);
        if (!playback) {
            return;
        }
        if ((playback.paused && !playback.autoplaying) || playback.ended) {
            void playback.play()?.catch?.(() => {});
        } else {
            playback.pause();
        }
    } catch {
        // Engine mid-rebuild.
    }
}

export function toggleMutedAction(store: VideoPlayerStore | null): void {
    if (!store) {
        return;
    }
    try {
        const vol = selectVolume(store.state);
        if (!vol) {
            return;
        }
        vol.setMuted(!(vol.muted || vol.volume === 0));
    } catch {
        // Engine mid-rebuild.
    }
}

export function seekByAction(store: VideoPlayerStore | null, seconds: number): void {
    if (!store) {
        return;
    }
    try {
        const time = selectTime(store.state);
        if (!time) {
            return;
        }
        void time.seek(time.currentTime + seconds)?.catch?.(() => {});
    } catch {
        // Engine mid-rebuild.
    }
}

export function seekToAction(store: VideoPlayerStore | null, seconds: number): void {
    if (!store) {
        return;
    }
    try {
        const time = selectTime(store.state);
        if (!time) {
            return;
        }
        void time.seek(Math.max(0, seconds))?.catch?.(() => {});
    } catch {
        // Engine mid-rebuild.
    }
}

export function setVolumeAction(store: VideoPlayerStore | null, value: number): void {
    if (!store) {
        return;
    }
    try {
        const vol = selectVolume(store.state);
        if (!vol) {
            return;
        }
        vol.setVolume(Math.min(1, Math.max(0, value)));
    } catch {
        // Engine mid-rebuild.
    }
}

export function setPlaybackRateAction(store: VideoPlayerStore | null, rate: number): void {
    if (!store) {
        return;
    }
    try {
        selectPlaybackRate(store.state)?.setPlaybackRate(rate);
    } catch {
        // Engine mid-rebuild.
    }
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
    try {
        selectTextTrack(store.state)?.toggleSubtitles();
    } catch {
        // Engine mid-rebuild.
    }
}
