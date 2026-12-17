// The track menu's caption rows: Off first, the engine's text tracks, the styled tracks and the
// image subtitles the player cannot show, last and disabled. Shared names get a CC or SUB tag.
import { describe, expect, it } from 'vitest';

import type { CaptionMenuState } from '../src/caption-format';
import type { CaptionChoice } from '../src/media-choices';
import {
    type EngineTextTrack,
    UNAVAILABLE_NOTE,
    captionBadge,
    textMenuEntries,
} from '../src/track-menu-entries';

function captionChoice(id: string, label: string, format: string): CaptionChoice {
    return {
        fonts: [],
        format,
        id,
        isDefault: false,
        kind: 'subtitles',
        label,
        language: null,
        src: `/api/media/${id}`,
    };
}

function engineTrack(id: string, label: string, kind: string): EngineTextTrack {
    return { id, kind, label, language: null };
}

const NO_STYLED: CaptionMenuState = { selection: { kind: 'default' }, tracks: [] };

describe('textMenuEntries', () => {
    it('lists Off first, then the engine text tracks', () => {
        const rows = textMenuEntries({
            menu: NO_STYLED,
            offId: 'off',
            tracks: [engineTrack('en', 'English', 'subtitles')],
            unavailable: [],
        });
        expect(rows.map((row) => row.id)).toEqual(['off', 'en']);
        expect(rows[0]?.label).toBe('Off');
    });

    it('puts the unavailable image subtitles last, disabled, with the note', () => {
        const rows = textMenuEntries({
            menu: NO_STYLED,
            offId: 'off',
            tracks: [engineTrack('en', 'English', 'subtitles')],
            unavailable: ['Japanese (PGS)'],
        });
        const last = rows.at(-1);
        expect(last).toEqual({
            badge: null,
            disabled: true,
            id: 'unavailable-0',
            kind: null,
            label: 'Japanese (PGS)',
            language: null,
            note: UNAVAILABLE_NOTE,
        });
    });

    it('tags two rows that share a name with CC for captions and SUB for subtitles', () => {
        const rows = textMenuEntries({
            menu: NO_STYLED,
            offId: 'off',
            tracks: [
                engineTrack('a', 'English', 'captions'),
                engineTrack('b', 'English', 'subtitles'),
            ],
            unavailable: [],
        });
        expect(rows.find((row) => row.id === 'a')?.badge).toBe('CC');
        expect(rows.find((row) => row.id === 'b')?.badge).toBe('SUB');
    });

    it('leaves a name that is listed once untagged', () => {
        const rows = textMenuEntries({
            menu: NO_STYLED,
            offId: 'off',
            tracks: [engineTrack('a', 'English', 'subtitles')],
            unavailable: [],
        });
        expect(rows.find((row) => row.id === 'a')?.badge).toBeNull();
    });

    it('adds the styled tracks of the room as styled rows after the engine tracks', () => {
        const menu: CaptionMenuState = {
            selection: { kind: 'default' },
            tracks: [captionChoice('ru', 'Russian', 'ass')],
        };
        const rows = textMenuEntries({
            menu,
            offId: 'off',
            tracks: [engineTrack('en', 'English', 'subtitles')],
            unavailable: [],
        });
        expect(rows.map((row) => row.id)).toEqual(['off', 'en', 'ru']);
        expect(rows[2]?.styled).toBe(true);
    });

    it('does not list a WebVTT track of the room as a styled row', () => {
        const menu: CaptionMenuState = {
            selection: { kind: 'default' },
            tracks: [captionChoice('vtt', 'English', 'vtt')],
        };
        const rows = textMenuEntries({ menu, offId: 'off', tracks: [], unavailable: [] });
        expect(rows.map((row) => row.id)).toEqual(['off']);
    });
});

describe('captionBadge', () => {
    it('shows nothing for a name listed once', () => {
        expect(captionBadge(new Map([['English', 1]]), 'English', 'captions')).toBeNull();
    });

    it('shows CC for a captions track and SUB for any other shared name', () => {
        const counts = new Map([['English', 2]]);
        expect(captionBadge(counts, 'English', 'captions')).toBe('CC');
        expect(captionBadge(counts, 'English', 'subtitles')).toBe('SUB');
    });
});
