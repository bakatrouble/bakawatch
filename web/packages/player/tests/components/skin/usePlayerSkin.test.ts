import { describe, expect, it, vi } from 'vitest';

vi.mock('@videojs/html', () => ({
    selectError: (state: { error?: { dismissError: () => void } }) => state.error,
    selectPlayback: () => null,
    selectPlaybackRate: () => null,
    selectTextTrack: () => null,
    selectTime: () => null,
    selectVolume: () => null,
}));

import { dismissPlayerError, selectSpeedAction } from '../../../src/components/skin/usePlayerSkin';

describe('selectSpeedAction', () => {
    it("sends a permitted viewer's pick as the room rate", () => {
        const sendRate = vi.fn();
        selectSpeedAction(null, 1.5, true, sendRate);
        expect(sendRate).toHaveBeenCalledTimes(1);
        expect(sendRate).toHaveBeenCalledWith(1.5);
    });

    it('sends nothing for a viewer without playback rights', () => {
        const sendRate = vi.fn();
        selectSpeedAction(null, 1.5, false, sendRate);
        expect(sendRate).not.toHaveBeenCalled();
    });

    it('does not throw for a permitted pick when no rate sender is provided', () => {
        expect(() => selectSpeedAction(null, 2, true, null)).not.toThrow();
    });
});

// Stands in for the media element inside a <video-player> host: `closest`
// resolves to the host whose `store` carries the engine state.
function rootWithStore(state: unknown): ParentNode {
    const host = { store: { state } };
    return { closest: () => host } as unknown as ParentNode;
}

describe('dismissPlayerError', () => {
    it('dismisses the engine error of the owning player', () => {
        const dismissError = vi.fn();
        dismissPlayerError(rootWithStore({ error: { dismissError } }));
        expect(dismissError).toHaveBeenCalledTimes(1);
    });

    it('does nothing without a player host', () => {
        const root = { closest: () => null } as unknown as ParentNode;
        expect(() => dismissPlayerError(root)).not.toThrow();
        expect(() => dismissPlayerError(null)).not.toThrow();
    });

    it('does nothing when no error is set', () => {
        expect(() => dismissPlayerError(rootWithStore({ error: undefined }))).not.toThrow();
    });
});
