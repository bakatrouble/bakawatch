// The track menu's format tag: each caption label maps to its source format, and a label
// with no known format shows no tag.

import { describe, expect, it } from 'vitest';

import { formatToneClass, formatsByLabel } from '../src/caption-format';
import type { CaptionChoice } from '../src/media-choices';

function track(label: string, format: string): CaptionChoice {
    return {
        fonts: [],
        format,
        id: label,
        isDefault: false,
        kind: 'subtitles',
        label,
        language: null,
        src: '/api/media/x',
    };
}

describe('caption format tags', () => {
    it('maps each label to its source format', () => {
        const formats = formatsByLabel([track('English', 'srt'), track('Russian', 'ass')]);
        expect(formats.get('English')).toBe('srt');
        expect(formats.get('Russian')).toBe('ass');
    });

    it('has no format for an unknown label', () => {
        const formats = formatsByLabel([track('English', 'srt')]);
        expect(formats.get('Off')).toBeUndefined();
    });

    it('leaves out tracks without a format', () => {
        const formats = formatsByLabel([track('English', '')]);
        expect(formats.has('English')).toBe(false);
    });

    it('colours each format, and leaves unknown ones neutral', () => {
        expect(formatToneClass('ass')).toContain('amber');
        expect(formatToneClass('SRT')).toContain('sky');
        expect(formatToneClass('vtt')).toContain('emerald');
        expect(formatToneClass('pgs')).toContain('muted-foreground');
    });
});
