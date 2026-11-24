import { describe, expect, it } from 'vitest';
import { STALL_NOTICE_MS, stallNoticeText, waitingText, waitNoticeText } from './buffering-wait';

const names = (userId: string): string => ({ 'mod-1': 'Mira', 'owner-1': 'Ola' })[userId] ?? userId;

describe('waitingText', () => {
    it('names one stalled viewer', () => {
        expect(waitingText({ viewers: ['mod-1'], capped: [] }, names)).toBe('Waiting for Mira…');
    });

    it('joins several stalled viewers in order', () => {
        expect(waitingText({ viewers: ['mod-1', 'owner-1'], capped: [] }, names)).toBe(
            'Waiting for Mira, Ola…',
        );
    });

    it('falls back to the user id for an unknown viewer', () => {
        expect(waitingText({ viewers: ['ghost'], capped: [] }, names)).toBe('Waiting for ghost…');
    });

    it('shows nothing when the room is not waiting', () => {
        expect(waitingText(null, names)).toBeNull();
        expect(waitingText({ viewers: [], capped: [] }, names)).toBeNull();
    });
});

describe('stallNoticeText', () => {
    it('names the viewer the wait stopped for and the 30 s cap', () => {
        expect(stallNoticeText({ userIds: ['mod-1'], atMs: 1000 }, 1000, names)).toBe(
            'Stopped waiting for Mira after 30 s',
        );
    });

    it('expires after the display window', () => {
        const notice = { userIds: ['mod-1'], atMs: 1000 };
        expect(stallNoticeText(notice, 1000 + STALL_NOTICE_MS, names)).not.toBeNull();
        expect(stallNoticeText(notice, 1000 + STALL_NOTICE_MS + 1, names)).toBeNull();
    });

    it('shows nothing without a notice', () => {
        expect(stallNoticeText(null, 1000, names)).toBeNull();
    });
});

describe('waitNoticeText', () => {
    const held = { wait: { viewers: ['mod-1'], capped: [] }, stallNotice: null };
    const dropped = { wait: null, stallNotice: { userIds: ['owner-1'], atMs: 1000 } };

    it('shows the wait while the room holds', () => {
        expect(waitNoticeText(held, false, names, 1000)).toBe('Waiting for Mira…');
    });

    it('shows the stopped note only while its window is open', () => {
        expect(waitNoticeText(dropped, true, names, 1000)).toBe(
            'Stopped waiting for Ola after 30 s',
        );
        expect(waitNoticeText(dropped, false, names, 1000)).toBeNull();
    });

    it('shows nothing without a wait or an open note', () => {
        expect(waitNoticeText(null, true, names, 1000)).toBeNull();
        expect(waitNoticeText({ wait: null, stallNotice: null }, true, names, 1000)).toBeNull();
    });
});
