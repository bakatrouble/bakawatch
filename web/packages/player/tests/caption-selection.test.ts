// Caption decision rules: no choice keeps the item default, an
// explicit off never turns back on, a chosen track stays chosen, and the
// device state picks a language, then the default, then the first track.

import { describe, expect, it } from 'vitest';

import {
    CAPTIONS_OFF_SELECTION,
    DEFAULT_CAPTION_SELECTION,
    captionLabelForSelection,
    captionLanguageForTrack,
    captionSelectionForDevice,
    trackForEngineLabel,
} from '../src/caption-selection';
import type { CaptionChoice } from '../src/media-choices';

function track({
    id,
    isDefault = false,
    label,
    language,
}: {
    id: string;
    isDefault?: boolean;
    label: string;
    language: string | null;
}): CaptionChoice {
    return {
        fonts: [],
        format: 'vtt',
        id,
        isDefault,
        kind: 'subtitles',
        label,
        language,
        src: '/api/media/vtt',
    };
}

const TRACKS = [
    track({ id: 'en-1', isDefault: true, label: 'English', language: 'en' }),
    track({ id: 'es-2', label: 'Spanish', language: 'es' }),
    track({ id: 'und-3', label: 'Commentary', language: null }),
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
            id: 'es-2',
            kind: 'track',
        });
        // Base subtags match (`en` ≈ `en-US`).
        expect(captionSelectionForDevice('on', 'en-US', TRACKS)).toEqual({
            id: 'en-1',
            kind: 'track',
        });
    });

    it('falls back to the item default, then the first track, when the language is not listed', () => {
        expect(captionSelectionForDevice('on', 'fr', TRACKS)).toEqual({
            id: 'en-1',
            kind: 'track',
        });
        const noDefault = [
            track({ id: 'es-2', label: 'Spanish', language: 'es' }),
            track({ id: 'fr-3', label: 'French', language: 'fr' }),
        ];
        expect(captionSelectionForDevice('on', 'de', noDefault)).toEqual({
            id: 'es-2',
            kind: 'track',
        });
    });

    it('matches a label for a track without a language', () => {
        expect(captionSelectionForDevice('on', 'Commentary', TRACKS)).toEqual({
            id: 'und-3',
            kind: 'track',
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
        expect(captionLabelForSelection({ id: 'es-2', kind: 'track' }, TRACKS)).toBe('Spanish');
        // A stale id has no engine track to show.
        expect(captionLabelForSelection({ id: 'gone', kind: 'track' }, TRACKS)).toBeNull();
    });
});

describe('duplicate caption labels', () => {
    // Two tracks named alike (yt-dlp names two language codes the same way):
    // the engine keys tracks by label, so each must still get its own label.
    const DUPLICATES = [
        track({ id: 'en-1', isDefault: true, label: 'English', language: 'en' }),
        track({ id: 'en-2', label: 'English', language: 'en-GB' }),
        track({ id: 'ass-3', label: 'English', language: 'en' }),
    ];

    it('gives every track a distinct engine label, the first keeping its own', () => {
        const labels = DUPLICATES.map((entry) =>
            captionLabelForSelection({ id: entry.id, kind: 'track' }, DUPLICATES),
        );
        expect(labels).toEqual(['English', 'English #2', 'English #3']);
    });

    it('resolves a control-bar pick to the track the viewer picked', () => {
        const pickedSecond = captionLabelForSelection({ id: 'en-2', kind: 'track' }, DUPLICATES);
        expect(pickedSecond).not.toBeNull();
        expect(trackForEngineLabel(pickedSecond ?? '', DUPLICATES)?.id).toBe('en-2');
        expect(trackForEngineLabel('English', DUPLICATES)?.id).toBe('en-1');
    });

    it('does not reuse a label another track already carries', () => {
        const tricky = [
            track({ id: 'a', label: 'English', language: 'en' }),
            track({ id: 'b', label: 'English #2', language: 'en-US' }),
            track({ id: 'c', label: 'English', language: 'en-GB' }),
        ];
        const labels = tricky.map((entry) =>
            captionLabelForSelection({ id: entry.id, kind: 'track' }, tricky),
        );
        expect(new Set(labels).size).toBe(3);
        expect(labels[1]).toBe('English #2');
    });
});

describe('captionLanguageForTrack', () => {
    it('records the BCP-47 tag, or the label when the track has none', () => {
        expect(captionLanguageForTrack(TRACKS[0])).toBe('en');
        expect(captionLanguageForTrack(TRACKS[2])).toBe('Commentary');
        expect(captionLanguageForTrack(track({ id: 'x', label: 'Auto', language: '  ' }))).toBe(
            'Auto',
        );
    });
});
