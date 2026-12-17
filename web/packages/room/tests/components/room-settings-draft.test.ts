// The YouTube mode of the room settings: the room's override (true, false, null) and the form's
// draft ('on', 'off', 'default') map to each other one-to-one.
import { describe, expect, it } from 'vitest';

import { toYoutubeDraft, youtubeOverride } from '../../src/components/room-settings-draft';

describe('toYoutubeDraft', () => {
    it('maps the three room values to the three draft values', () => {
        expect(toYoutubeDraft(true)).toBe('on');
        expect(toYoutubeDraft(false)).toBe('off');
        expect(toYoutubeDraft(null)).toBe('default');
    });
});

describe('youtubeOverride', () => {
    it('maps the three draft values back to the room values', () => {
        expect(youtubeOverride('on')).toBe(true);
        expect(youtubeOverride('off')).toBe(false);
        expect(youtubeOverride('default')).toBeNull();
    });

    it('is the inverse of toYoutubeDraft for every room value', () => {
        for (const value of [true, false, null] as const) {
            expect(youtubeOverride(toYoutubeDraft(value))).toBe(value);
        }
    });
});
