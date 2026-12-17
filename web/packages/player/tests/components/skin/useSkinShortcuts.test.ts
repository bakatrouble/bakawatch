// Seek keys on the player skin: a viewer without playback rights cannot seek by
// digit, Home or End, the same as by arrow keys. Drives the hook's key handler,
// with the engine's time selector replaced by a stub.

import type * as videoHtml from '@videojs/html';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { computed } from 'vue';

const time = vi.hoisted(() => ({
    currentTime: 0,
    duration: 100,
    seek: vi.fn((_seconds: number) => Promise.resolve()),
}));

vi.mock('@videojs/html', async (importOriginal) => ({
    ...(await importOriginal<typeof videoHtml>()),
    selectTime: () => time,
}));

import { useSkinShortcuts } from '../../../src/components/skin/useSkinShortcuts';

function keyEvent(key: string): KeyboardEvent {
    return {
        altKey: false,
        ctrlKey: false,
        key,
        metaKey: false,
        preventDefault: vi.fn(),
        stopPropagation: vi.fn(),
        target: null,
    } as unknown as KeyboardEvent;
}

function shortcutsFor(canControl: boolean) {
    const announce = vi.fn();
    const shortcuts = useSkinShortcuts({
        announce,
        canControl: computed(() => canControl),
        emit: vi.fn() as never,
        flash: vi.fn(),
        host: () => null,
        store: () => ({ state: {} }) as unknown as videoHtml.VideoPlayerStore,
        volumeLevel: () => 'high',
    });
    return { announce, shortcuts };
}

beforeEach(() => {
    // isEditable checks the event target against HTMLElement; the suite runs in node.
    vi.stubGlobal('HTMLElement', Object);
});

afterEach(() => {
    vi.clearAllMocks();
    vi.unstubAllGlobals();
});

describe('seek keys on the player skin', () => {
    it.each(['0', '5', 'Home', 'End'])('does not seek or announce for a guest on %s', (key) => {
        const { announce, shortcuts } = shortcutsFor(false);
        shortcuts.onKeyDown(keyEvent(key));
        expect(time.seek).not.toHaveBeenCalled();
        expect(announce).not.toHaveBeenCalled();
    });

    it('seeks by digit for a viewer with playback rights', () => {
        const { announce, shortcuts } = shortcutsFor(true);
        shortcuts.onKeyDown(keyEvent('5'));
        expect(time.seek).toHaveBeenCalledWith(50);
        expect(announce).toHaveBeenCalledTimes(1);
    });

    it('seeks to the ends for a viewer with playback rights', () => {
        const { shortcuts } = shortcutsFor(true);
        shortcuts.onKeyDown(keyEvent('Home'));
        shortcuts.onKeyDown(keyEvent('End'));
        expect(time.seek.mock.calls).toEqual([[0], [100]]);
    });
});
