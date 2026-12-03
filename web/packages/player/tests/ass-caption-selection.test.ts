// The styled-track pick: the overlay draws the ASS/SSA track the selection names, and
// nothing when captions are off or a WebVTT track is chosen.

import { describe, expect, it } from 'vitest';

import {
    CAPTIONS_OFF_SELECTION,
    DEFAULT_CAPTION_SELECTION,
    assCaptionForSelection,
} from '../src/caption-selection';
import type { CaptionChoice } from '../src/media-choices';

function track(overrides: Partial<CaptionChoice> & Pick<CaptionChoice, 'id' | 'label'>) {
    return {
        fonts: [],
        format: 'vtt',
        isDefault: false,
        kind: 'subtitles',
        language: null,
        src: '/api/media/x',
        ...overrides,
    } satisfies CaptionChoice;
}

const TRACKS: CaptionChoice[] = [
    track({ format: 'vtt', id: 'en-1', isDefault: true, label: 'English' }),
    track({ fonts: ['/api/media/font-a'], format: 'ass', id: 'es-2', label: 'Spanish (ASS)' }),
];

describe('assCaptionForSelection', () => {
    it('returns the styled track the selection names', () => {
        const picked = assCaptionForSelection({ id: 'es-2', kind: 'track' }, TRACKS);
        expect(picked?.id).toBe('es-2');
        expect(picked?.fonts).toEqual(['/api/media/font-a']);
    });

    it('returns null when the selection names a WebVTT track', () => {
        expect(assCaptionForSelection({ id: 'en-1', kind: 'track' }, TRACKS)).toBeNull();
    });

    it('returns null when captions are off', () => {
        expect(assCaptionForSelection(CAPTIONS_OFF_SELECTION, TRACKS)).toBeNull();
    });

    it('returns the styled track when it is the default one', () => {
        const withAssDefault = TRACKS.map((entry) => ({
            ...entry,
            isDefault: entry.format === 'ass',
        }));
        expect(assCaptionForSelection(DEFAULT_CAPTION_SELECTION, withAssDefault)?.id).toBe('es-2');
    });

    it('returns null for the default selection when the default is WebVTT', () => {
        expect(assCaptionForSelection(DEFAULT_CAPTION_SELECTION, TRACKS)).toBeNull();
    });
});
