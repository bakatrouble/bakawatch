import { describe, expect, it } from 'vitest';

import { requestCaptionPick } from '../src/caption-choices';
import { captionsHidden } from '../src/second-caption';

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
