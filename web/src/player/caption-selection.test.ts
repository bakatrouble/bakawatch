// Caption decision rules (SYNC-268): no choice keeps the item default, an
// explicit off never turns back on, a chosen track stays chosen, and the
// device state picks a language, then the default, then the first track.

import { describe, expect, it } from 'vitest';
import {
    CAPTIONS_OFF_SELECTION,
    captionLabelForSelection,
    captionLanguageForTrack,
    captionSelectionForDevice,
    DEFAULT_CAPTION_SELECTION,
} from './caption-selection';
import type { CaptionChoice } from './media-choices';

function track(
    id: string,
    label: string,
    language: string | null,
    isDefault = false,
): CaptionChoice {
    return { id, label, language, kind: 'subtitles', isDefault, src: '/api/media/vtt' };
}

const TRACKS = [
    track('en-1', 'English', 'en', true),
    track('es-2', 'Spanish', 'es'),
    track('und-3', 'Commentary', null),
];

describe('captionSelectionForDevice', () => {
    it('keeps the item default when the device has no stored choice', () => {
        expect(captionSelectionForDevice(null, null, TRACKS)).toEqual(DEFAULT_CAPTION_SELECTION);
        expect(captionSelectionForDevice(null, 'es', TRACKS)).toEqual(DEFAULT_CAPTION_SELECTION);
    });

    it('keeps an explicit off, whatever language was stored', () => {
        expect(captionSelectionForDevice('off', null, TRACKS)).toEqual(CAPTIONS_OFF_SELECTION);
        expect(captionSelectionForDevice('off', 'es', TRACKS)).toEqual({ kind: 'off' });
    });

    it('picks the preferred language when it is on', () => {
        expect(captionSelectionForDevice('on', 'es', TRACKS)).toEqual({
            kind: 'track',
            id: 'es-2',
        });
        // Base subtags match (`en` ≈ `en-US`).
        expect(captionSelectionForDevice('on', 'en-US', TRACKS)).toEqual({
            kind: 'track',
            id: 'en-1',
        });
    });

    it('falls back to the item default, then the first track, when the language is not listed', () => {
        expect(captionSelectionForDevice('on', 'fr', TRACKS)).toEqual({
            kind: 'track',
            id: 'en-1',
        });
        const noDefault = [track('es-2', 'Spanish', 'es'), track('fr-3', 'French', 'fr')];
        expect(captionSelectionForDevice('on', 'de', noDefault)).toEqual({
            kind: 'track',
            id: 'es-2',
        });
    });

    it('matches a label for a track without a language', () => {
        expect(captionSelectionForDevice('on', 'Commentary', TRACKS)).toEqual({
            kind: 'track',
            id: 'und-3',
        });
    });

    it('reads no tracks as the default selection', () => {
        expect(captionSelectionForDevice('on', 'es', [])).toEqual(DEFAULT_CAPTION_SELECTION);
    });
});

describe('captionLabelForSelection', () => {
    it('shows nothing when off', () => {
        expect(captionLabelForSelection(CAPTIONS_OFF_SELECTION, TRACKS)).toBeNull();
    });

    it('shows the default track label for no choice yet', () => {
        expect(captionLabelForSelection(DEFAULT_CAPTION_SELECTION, TRACKS)).toBe('English');
        expect(captionLabelForSelection(DEFAULT_CAPTION_SELECTION, [])).toBeNull();
    });

    it('shows the chosen track label', () => {
        expect(captionLabelForSelection({ kind: 'track', id: 'es-2' }, TRACKS)).toBe('Spanish');
        // A stale id has no engine track to show.
        expect(captionLabelForSelection({ kind: 'track', id: 'gone' }, TRACKS)).toBeNull();
    });
});

describe('captionLanguageForTrack', () => {
    it('records the BCP-47 tag, or the label when the track has none', () => {
        expect(captionLanguageForTrack(TRACKS[0])).toBe('en');
        expect(captionLanguageForTrack(TRACKS[2])).toBe('Commentary');
        expect(captionLanguageForTrack(track('x', 'Auto', '  '))).toBe('Auto');
    });
});
