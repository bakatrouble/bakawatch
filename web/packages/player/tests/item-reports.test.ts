import { describe, expect, it, vi } from 'vitest';

import {
    type ReportableItem,
    createOncePerItem,
    durationToReport,
    errorToReport,
    titleToReport,
} from '../src/item-reports';

function item(overrides: Partial<ReportableItem> = {}): ReportableItem {
    return { id: 'item-1', ingestStatus: 'ready', name: 'Clip', ...overrides };
}

describe('errorToReport', () => {
    it('reports the player error for the current ready item', () => {
        expect(errorToReport(item(), 'item-1', ' source not supported ')).toBe(
            'source not supported',
        );
    });

    it('falls back to a fixed text for a blank message', () => {
        expect(errorToReport(item(), 'item-1', '   ')).toBe('playback error');
    });

    it('does not report an item that is not the current one', () => {
        expect(errorToReport(item(), 'item-2', 'boom')).toBeNull();
        expect(errorToReport(null, 'item-1', 'boom')).toBeNull();
        expect(errorToReport(item(), '', 'boom')).toBeNull();
    });

    it('does not report again while the room already shows the item failed', () => {
        expect(errorToReport(item({ ingestStatus: 'error' }), 'item-1', 'boom')).toBeNull();
    });

    it('reports a later failure once a retry reset the item to resolving or ready', () => {
        expect(errorToReport(item({ ingestStatus: 'resolving' }), 'item-1', 'boom')).toBe('boom');
        expect(errorToReport(item({ ingestStatus: 'ready' }), 'item-1', 'boom')).toBe('boom');
    });
});

describe('durationToReport', () => {
    it('reports a positive duration for a current item with none', () => {
        expect(durationToReport(item(), 'item-1', 3.2)).toBe(3.2);
        expect(durationToReport(item({ durationSeconds: null }), 'item-1', 3.2)).toBe(3.2);
        expect(durationToReport(item({ durationSeconds: 0 }), 'item-1', 3.2)).toBe(3.2);
    });

    it('never overwrites a known duration', () => {
        expect(durationToReport(item({ durationSeconds: 90 }), 'item-1', 3.2)).toBeNull();
        expect(durationToReport(item({ durationSeconds: 0.5 }), 'item-1', 3.2)).toBeNull();
    });

    it('treats a non-positive, non-finite or missing stored duration as unknown', () => {
        for (const durationSeconds of [-5, Number.NaN, Number.POSITIVE_INFINITY]) {
            expect(durationToReport(item({ durationSeconds }), 'item-1', 3.2)).toBe(3.2);
        }
        expect(durationToReport(item(), 'item-1', 3.2)).toBe(3.2);
    });

    it('skips live broadcasts, which have no fixed length', () => {
        expect(durationToReport(item({ isLive: true }), 'item-1', 3.2)).toBeNull();
    });

    it('rejects non-positive and non-finite player values', () => {
        expect(durationToReport(item(), 'item-1', 0)).toBeNull();
        expect(durationToReport(item(), 'item-1', -1)).toBeNull();
        expect(durationToReport(item(), 'item-1', Number.NaN)).toBeNull();
        expect(durationToReport(item(), 'item-1', Number.POSITIVE_INFINITY)).toBeNull();
    });

    it('only reports for the current item', () => {
        expect(durationToReport(item(), 'item-2', 3.2)).toBeNull();
        expect(durationToReport(null, 'item-1', 3.2)).toBeNull();
    });
});

describe('titleToReport', () => {
    it('reports a new title for the current item, trimmed', () => {
        expect(titleToReport(item(), 'item-1', '  Real Title ')).toBe('Real Title');
    });

    it('skips a blank title and a title the item already has', () => {
        expect(titleToReport(item(), 'item-1', '   ')).toBeNull();
        expect(titleToReport(item(), 'item-1', 'Clip')).toBeNull();
    });

    it('only reports for the current item', () => {
        expect(titleToReport(item(), 'item-2', 'Real Title')).toBeNull();
    });
});

describe('createOncePerItem', () => {
    it('lets each kind through once for an item', () => {
        const gate = createOncePerItem();
        const send = vi.fn(() => true);
        expect(gate.sendOnce('duration', 'item-1', send)).toBe(true);
        expect(gate.sendOnce('duration', 'item-1', send)).toBe(false);
        expect(gate.sendOnce('title', 'item-1', send)).toBe(true);
        expect(gate.sendOnce('title', 'item-1', send)).toBe(false);
        expect(send).toHaveBeenCalledTimes(2);
    });

    it('starts over when the current item changes', () => {
        const gate = createOncePerItem();
        const send = vi.fn(() => true);
        expect(gate.sendOnce('duration', 'item-1', send)).toBe(true);
        expect(gate.sendOnce('duration', 'item-2', send)).toBe(true);
        expect(gate.sendOnce('duration', 'item-1', send)).toBe(true);
    });

    it('does not count a refused send, so the next event tries again', () => {
        const gate = createOncePerItem();
        const send = vi.fn(() => false);
        expect(gate.sendOnce('duration', 'item-1', send)).toBe(false);
        send.mockReturnValue(true);
        expect(gate.sendOnce('duration', 'item-1', send)).toBe(true);
        expect(gate.sendOnce('duration', 'item-1', send)).toBe(false);
        expect(send).toHaveBeenCalledTimes(2);
    });
});
