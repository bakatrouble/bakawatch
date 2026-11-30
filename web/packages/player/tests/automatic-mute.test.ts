import { describe, expect, it } from 'vitest';

import { consumeAutomaticMute, markAutomaticMute } from '../src/automatic-mute';

describe('automatic mute marks', () => {
    it('is consumed once for a marked element', () => {
        const media = {};
        markAutomaticMute(media);
        expect(consumeAutomaticMute(media)).toBe(true);
        expect(consumeAutomaticMute(media)).toBe(false);
    });

    it('does not affect other elements', () => {
        const marked = {};
        const other = {};
        markAutomaticMute(marked);
        expect(consumeAutomaticMute(other)).toBe(false);
        expect(consumeAutomaticMute(marked)).toBe(true);
    });
});
