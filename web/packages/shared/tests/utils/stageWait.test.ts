import { describe, expect, it } from 'vitest';

import { stageWait } from '../../src/utils/stageWait';

const base = { ingestStatus: 'ready', playableUrl: 'x', sourceUrl: 'https://example.com/a.mp4' };

describe('stageWait', () => {
    it('waits for nothing without a current item', () => {
        expect(stageWait(null)).toEqual({ spinner: false, text: null });
    });

    it('waits for nothing once an item failed; the row shows the error', () => {
        expect(stageWait({ ...base, ingestStatus: 'error' })).toEqual({
            spinner: false,
            text: null,
        });
    });

    it('shows resolving while the URL is being resolved', () => {
        expect(stageWait({ ...base, ingestStatus: 'resolving' })).toEqual({
            spinner: true,
            text: 'Resolving...',
        });
    });

    it("waits for the owner's file when a local item has no source yet", () => {
        expect(stageWait({ ingestStatus: 'ready', playableUrl: '', sourceUrl: '' })).toEqual({
            spinner: true,
            text: "Waiting for the owner's file...",
        });
    });

    it('prepares a ready item whose source is not on the stage yet', () => {
        expect(stageWait(base)).toEqual({ spinner: true, text: 'Preparing...' });
    });
});
