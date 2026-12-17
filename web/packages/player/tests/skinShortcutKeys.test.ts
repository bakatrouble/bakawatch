// The skin's key table: each key runs one action, and keys with no action are left alone.
import { type Mock, describe, expect, it, vi } from 'vitest';

import { type ShortcutActions, dispatchShortcut } from '../src/components/skin/skinShortcutKeys';

type RecordedActions = { [K in keyof ShortcutActions]: Mock<ShortcutActions[K]> };

function recordingActions(): RecordedActions {
    return {
        mute: vi.fn<ShortcutActions['mute']>(),
        pip: vi.fn<ShortcutActions['pip']>(),
        seekBy: vi.fn<ShortcutActions['seekBy']>(),
        seekPercent: vi.fn<ShortcutActions['seekPercent']>(),
        speed: vi.fn<ShortcutActions['speed']>(),
        toggleFullscreen: vi.fn<ShortcutActions['toggleFullscreen']>(),
        togglePaused: vi.fn<ShortcutActions['togglePaused']>(),
        toggleSubtitles: vi.fn<ShortcutActions['toggleSubtitles']>(),
        volumeBy: vi.fn<ShortcutActions['volumeBy']>(),
    };
}

describe('dispatchShortcut', () => {
    it('maps space and k to play or pause', () => {
        for (const key of [' ', 'k']) {
            const actions = recordingActions();
            expect(dispatchShortcut(actions, key)).toBe(true);
            expect(actions.togglePaused).toHaveBeenCalledTimes(1);
        }
    });

    it('seeks 10 seconds with the arrows and j/l, and steps volume with up and down', () => {
        const actions = recordingActions();
        dispatchShortcut(actions, 'ArrowRight');
        dispatchShortcut(actions, 'j');
        expect(actions.seekBy.mock.calls).toEqual([[10], [-10]]);
        dispatchShortcut(actions, 'ArrowUp');
        dispatchShortcut(actions, 'ArrowDown');
        expect(actions.volumeBy).toHaveBeenCalledTimes(2);
        expect(actions.volumeBy.mock.calls[0]?.[0]).toBeGreaterThan(0);
        expect(actions.volumeBy.mock.calls[1]?.[0]).toBeLessThan(0);
    });

    it('seeks to a tenth of the duration per digit, and to the ends with Home and End', () => {
        const actions = recordingActions();
        dispatchShortcut(actions, '5');
        dispatchShortcut(actions, 'Home');
        dispatchShortcut(actions, 'End');
        expect(actions.seekPercent.mock.calls).toEqual([[50], [0], [100]]);
    });

    it('maps the speed and caption keys', () => {
        const actions = recordingActions();
        dispatchShortcut(actions, '>');
        dispatchShortcut(actions, '<');
        dispatchShortcut(actions, 'c');
        expect(actions.speed.mock.calls).toEqual([[true], [false]]);
        expect(actions.toggleSubtitles).toHaveBeenCalledTimes(1);
    });

    it('leaves unbound keys alone and reports them as not handled', () => {
        const actions = recordingActions();
        expect(dispatchShortcut(actions, 'q')).toBe(false);
        expect(Object.values(actions).every((fn) => fn.mock.calls.length === 0)).toBe(true);
    });
});
