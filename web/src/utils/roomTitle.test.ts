import { describe, expect, it } from 'vitest';
import { roomTitle } from './roomTitle';

describe('roomTitle', () => {
    it('falls back to the slug when no name is set', () => {
        expect(roomTitle('plain-slug', null)).toBe('plain-slug');
        expect(roomTitle('plain-slug', undefined)).toBe('plain-slug');
    });

    it('falls back to the slug for an empty name', () => {
        expect(roomTitle('plain-slug', '')).toBe('plain-slug');
    });

    it('falls back to the slug for a whitespace-only name', () => {
        expect(roomTitle('plain-slug', '   ')).toBe('plain-slug');
    });

    it('returns the display name when set', () => {
        expect(roomTitle('plain-slug', 'Cozy Lounge')).toBe('Cozy Lounge');
    });

    it('returns unicode names unchanged', () => {
        expect(roomTitle('plain-slug', 'カフェ ☕ night')).toBe('カフェ ☕ night');
    });
});
