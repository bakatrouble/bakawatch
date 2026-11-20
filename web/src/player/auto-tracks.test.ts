import { describe, expect, it } from 'vitest';
import { autoDubbedLabelSet, isAutoEntry, splitMenuEntries } from './auto-tracks';

describe('autoDubbedLabelSet', () => {
    it('includes labels whose every entry is auto-dubbed', () => {
        const labels = autoDubbedLabelSet([
            { label: 'English', autoDubbed: false },
            { label: 'Deutsch (auto)', autoDubbed: true },
            { label: 'Deutsch (auto)', autoDubbed: true },
        ]);
        expect([...labels]).toEqual(['Deutsch (auto)']);
    });

    it('excludes a label with mixed auto and manual entries', () => {
        const labels = autoDubbedLabelSet([
            { label: 'English', autoDubbed: true },
            { label: 'English', autoDubbed: false },
        ]);
        expect(labels.has('English')).toBe(false);
    });

    it('is empty for manual-only or empty input', () => {
        expect(autoDubbedLabelSet([{ label: 'English', autoDubbed: false }]).size).toBe(0);
        expect(autoDubbedLabelSet([]).size).toBe(0);
    });
});

describe('splitMenuEntries', () => {
    it('splits captions on the track kind and keeps Off manual', () => {
        const entries = [
            { id: 'off', label: 'Off' },
            { id: 'm', label: 'English', kind: 'subtitles' },
            { id: 'a', label: 'English (auto)', kind: 'captions' },
        ];
        const { manual, auto } = splitMenuEntries(entries, 'captions', new Set());
        expect(manual.map((entry) => entry.id)).toEqual(['off', 'm']);
        expect(auto.map((entry) => entry.id)).toEqual(['a']);
    });

    it('splits audio on the auto-dubbed label set in server order', () => {
        const entries = [
            { id: 'orig', label: 'English' },
            { id: 'dub', label: 'Deutsch (auto)' },
        ];
        const { manual, auto } = splitMenuEntries(entries, 'audio', new Set(['Deutsch (auto)']));
        expect(manual.map((entry) => entry.id)).toEqual(['orig']);
        expect(auto.map((entry) => entry.id)).toEqual(['dub']);
    });

    it('keeps audio manual when no label is automatic', () => {
        const entries = [{ id: 'orig', label: 'English' }];
        const { manual, auto } = splitMenuEntries(entries, 'audio', new Set());
        expect(manual).toHaveLength(1);
        expect(auto).toHaveLength(0);
    });

    it('isAutoEntry matches captions by kind and audio by label', () => {
        expect(isAutoEntry({ id: 'a', label: 'X', kind: 'captions' }, 'captions', new Set())).toBe(
            true,
        );
        expect(isAutoEntry({ id: 'a', label: 'X', kind: 'subtitles' }, 'captions', new Set())).toBe(
            false,
        );
        expect(isAutoEntry({ id: 'a', label: 'X' }, 'audio', new Set(['X']))).toBe(true);
        expect(isAutoEntry({ id: 'a', label: 'X' }, 'audio', new Set())).toBe(false);
    });
});
