import { describe, expect, it } from 'vitest';
import { parseItemMediaChoices } from './media-choices';

function extras(audioTracks: unknown): Record<string, unknown> {
    return { mediaStreams: [], textTracks: [], audioTracks };
}

describe('parseItemMediaChoices audio autoDubbed', () => {
    it('marks auto-dubbed renditions', () => {
        const parsed = parseItemMediaChoices(
            extras([
                { id: 'orig', label: 'English', isDefault: true },
                { id: 'dub', label: 'English (auto)', autoDubbed: true },
            ]),
        );
        expect(parsed.audios).toHaveLength(2);
        expect(parsed.audios[0]).toMatchObject({ id: 'orig', autoDubbed: false });
        expect(parsed.audios[1]).toMatchObject({ id: 'dub', autoDubbed: true });
    });

    it('defaults a missing flag to manual', () => {
        const parsed = parseItemMediaChoices(
            extras([{ id: 'a', label: 'English', language: 'en', isDefault: false }]),
        );
        expect(parsed.audios).toEqual([
            { id: 'a', label: 'English', language: 'en', isDefault: false, autoDubbed: false },
        ]);
    });

    it('only boolean true counts as auto-dubbed', () => {
        const parsed = parseItemMediaChoices(
            extras([
                { id: 'a', label: 'A', autoDubbed: 1 },
                { id: 'b', label: 'B', autoDubbed: 'yes' },
                { id: 'c', label: 'C', autoDubbed: false },
            ]),
        );
        expect(parsed.audios.map((track) => track.autoDubbed)).toEqual([false, false, false]);
    });

    it('skips entries without an id and non-array input', () => {
        expect(parseItemMediaChoices(extras(undefined)).audios).toEqual([]);
        expect(parseItemMediaChoices(extras([{ label: 'No id' }])).audios).toEqual([]);
    });
});
