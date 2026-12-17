import { describe, expect, it } from 'vitest';

import { requestCaptionPick } from '../src/caption-choices';
import { assCaptionForLabel } from '../src/caption-selection';
import type { CaptionChoice } from '../src/media-choices';
import {
    captionsHidden,
    secondaryCaptionFor,
    secondaryMenuView,
    setSecondaryCaptionLabel,
} from '../src/second-caption';

function styled(id: string, src: string): CaptionChoice {
    return {
        fonts: [],
        format: 'ass',
        id,
        isDefault: false,
        kind: 'subtitles',
        label: 'Spanish (ASS)',
        language: 'es',
        src,
    };
}

describe('the second track across items with different track sets', () => {
    it('follows the pick to the next item ASS track, and is dropped where the item has none', () => {
        setSecondaryCaptionLabel('Spanish (ASS)');
        const primary = 'English';
        const first = [styled('es-2', '/api/a.ass')];
        const next = [styled('es-9', '/api/b.ass')];
        const none: CaptionChoice[] = [];

        expect(assCaptionForLabel(secondaryCaptionFor(primary), first)?.src).toBe('/api/a.ass');
        expect(assCaptionForLabel(secondaryCaptionFor(primary), next)?.src).toBe('/api/b.ass');
        expect(assCaptionForLabel(secondaryCaptionFor(primary), none)).toBeNull();
        // A pick that repeats the primary is not drawn twice.
        expect(secondaryCaptionFor('Spanish (ASS)')).toBeNull();
        setSecondaryCaptionLabel(null);
    });
});

describe('the second track menu', () => {
    it('selects the picked track, not an unavailable row that shares its label', () => {
        setSecondaryCaptionLabel('English #2');
        const rows = [
            { disabled: true, id: 'unavailable-0', label: 'English #2' },
            { disabled: false, id: 'en-2', label: 'English #2' },
        ];
        expect(secondaryMenuView(rows, 'off', 'English').selected).toBe('en-2');
        setSecondaryCaptionLabel(null);
    });
});

describe('the captions state the second track follows', () => {
    it('hides the second track with an off pick and shows it again on a track pick', () => {
        requestCaptionPick({ kind: 'off' });
        expect(captionsHidden.value).toBe(true);
        requestCaptionPick({ kind: 'track', label: 'English' });
        expect(captionsHidden.value).toBe(false);
        requestCaptionPick({ kind: 'off' });
        requestCaptionPick({ kind: 'on' });
        expect(captionsHidden.value).toBe(false);
    });
});
