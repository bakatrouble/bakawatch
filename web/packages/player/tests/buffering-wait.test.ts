import { describe, expect, it } from 'vitest';

import { stallNoticeText, waitingText } from '../src/buffering-wait';

const names = (userId: string): string => ({ 'mod-1': 'Mira', 'owner-1': 'Ola' })[userId] ?? userId;

describe('waitingText', () => {
    it('names one stalled viewer', () => {
        expect(waitingText({ capped: [], viewers: ['mod-1'] }, names)).toBe('Waiting for Mira...');
    });

    it('joins several stalled viewers in order', () => {
        expect(waitingText({ capped: [], viewers: ['mod-1', 'owner-1'] }, names)).toBe(
            'Waiting for Mira, Ola...',
        );
    });

    it('falls back to the user id for an unknown viewer', () => {
        expect(waitingText({ capped: [], viewers: ['ghost'] }, names)).toBe('Waiting for ghost...');
    });

    it('shows nothing when the room is not waiting', () => {
        expect(waitingText(null, names)).toBeNull();
        expect(waitingText({ capped: [], viewers: [] }, names)).toBeNull();
    });
});

describe('stallNoticeText', () => {
    it('names the viewer the wait stopped for and the 30 s cap', () => {
        expect(stallNoticeText({ atMs: 1000, userIds: ['mod-1'] }, 1000, names)).toBe(
            'Stopped waiting for Mira after 30 s',
        );
    });

    it('stays up for 8 s after the wait ended, then expires', () => {
        const notice = { atMs: 1000, userIds: ['mod-1'] };
        expect(stallNoticeText(notice, 1000 + 8000, names)).not.toBeNull();
        expect(stallNoticeText(notice, 1000 + 8001, names)).toBeNull();
    });

    it('shows nothing for a notice that names nobody', () => {
        expect(stallNoticeText({ atMs: 1000, userIds: [] }, 1000, names)).toBeNull();
    });

    it('shows nothing without a notice', () => {
        expect(stallNoticeText(null, 1000, names)).toBeNull();
    });
});
