// The key table of the player skin: which key runs which action. The actions themselves
// come in through ShortcutActions, so the table is tested without a player.

import { VOLUME_STEP } from './usePlayerSkin';

// What a key press can trigger, grouped so the dispatch table stays small.
export interface ShortcutActions {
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

export function dispatchShortcut(actions: ShortcutActions, key: string): boolean {
    if (applyTransportKey(actions, key)) {
        return true;
    }
    if (applySeekKey(actions, key)) {
        return true;
    }
    return applySettingsKey(actions, key);
}
