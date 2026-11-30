import { describe, expect, it } from 'vitest';

import { autoDubbedLabelSet, splitMenuEntries } from '../src/auto-tracks';

describe('autoDubbedLabelSet', () => {
    it('includes labels whose every entry is auto-dubbed', () => {
        const labels = autoDubbedLabelSet([
            { autoDubbed: false, label: 'English' },
            { autoDubbed: true, label: 'Deutsch (auto)' },
            { autoDubbed: true, label: 'Deutsch (auto)' },
        ]);
        expect([...labels]).toEqual(['Deutsch (auto)']);
    });

    it('excludes a label with mixed auto and manual entries', () => {
        const labels = autoDubbedLabelSet([
            { autoDubbed: true, label: 'English' },
            { autoDubbed: false, label: 'English' },
        ]);
        expect(labels.has('English')).toBe(false);
    });

    it('is empty for manual-only or empty input', () => {
        expect(autoDubbedLabelSet([{ autoDubbed: false, label: 'English' }]).size).toBe(0);
        expect(autoDubbedLabelSet([]).size).toBe(0);
    });
});

describe('splitMenuEntries', () => {
    it('splits captions on the track kind and keeps Off manual', () => {
        const entries = [
            { id: 'off', label: 'Off' },
            { id: 'm', kind: 'subtitles', label: 'English' },
            { id: 'a', kind: 'captions', label: 'English (auto)' },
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

    it('splits captions by track kind, ignoring the audio label set', () => {
        const entries = [
            { id: 'manual', kind: 'subtitles', label: 'English' },
            { id: 'auto', kind: 'captions', label: 'Deutsch (auto)' },
        ];
        const { manual, auto } = splitMenuEntries(
            entries,
            'captions',
            new Set(['English', 'Deutsch (auto)']),
        );
        expect(manual.map((entry) => entry.id)).toEqual(['manual']);
        expect(auto.map((entry) => entry.id)).toEqual(['auto']);
    });

    it('splits audio by label, ignoring the track kind', () => {
        const entries = [
            { id: 'orig', kind: 'captions', label: 'English' },
            { id: 'dub', kind: 'subtitles', label: 'Deutsch (auto)' },
            { id: 'near', kind: 'captions', label: 'Deutsch' },
        ];
        const { manual, auto } = splitMenuEntries(entries, 'audio', new Set(['Deutsch (auto)']));
        expect(manual.map((entry) => entry.id)).toEqual(['orig', 'near']);
        expect(auto.map((entry) => entry.id)).toEqual(['dub']);
    });
});
