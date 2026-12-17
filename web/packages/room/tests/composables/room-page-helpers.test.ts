// The room page's pure helpers: who sends the anonymous identity pair, and how the room's items
// read as playlist rows before the snapshot arrives.
import { describe, expect, it, vi } from 'vitest';

import { anonymousPairFor, roomItemsAsSnapshot } from '../../src/composables/room-page-helpers';

const identity = { secret: 'shh', uid: 'u1' };

describe('anonymousPairFor', () => {
    it('sends the pair for an anonymous viewer whose stored identity is theirs', () => {
        expect(anonymousPairFor('anonymous', 'u1', () => identity)).toEqual({
            userId: 'u1',
            userSecret: 'shh',
        });
    });

    it('sends nothing for a logged-in user, without reading the stored identity', () => {
        const ensure = vi.fn(() => identity);
        expect(anonymousPairFor('user', 'u1', ensure)).toBeNull();
        expect(ensure).not.toHaveBeenCalled();
    });

    it('sends nothing before the viewer has a uid', () => {
        expect(anonymousPairFor('anonymous', null, () => identity)).toBeNull();
    });

    it('sends nothing when the stored identity belongs to someone else', () => {
        expect(anonymousPairFor('anonymous', 'u2', () => identity)).toBeNull();
    });
});

describe('roomItemsAsSnapshot', () => {
    it('shapes each room item as a ready playlist row with no media yet', () => {
        const [row] = roomItemsAsSnapshot([{ id: 'i1', isLive: true, name: 'Clip' }]);
        expect(row).toEqual({
            author: null,
            chapters: [],
            id: 'i1',
            ingestError: null,
            ingestStatus: 'ready',
            isLive: true,
            mimeType: null,
            name: 'Clip',
            playableUrl: '',
            sourceUrl: '',
            sponsorSegments: [],
            thumbnailUrl: null,
        });
    });

    it('keeps the room order and returns nothing for an empty room', () => {
        const rows = roomItemsAsSnapshot([
            { id: 'b', isLive: false, name: 'B' },
            { id: 'a', isLive: false, name: 'A' },
        ]);
        expect(rows.map((row) => row.id)).toEqual(['b', 'a']);
        expect(roomItemsAsSnapshot([])).toEqual([]);
    });
});
