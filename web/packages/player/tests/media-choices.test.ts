import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { describe, expect, it } from 'vitest';
import { parseItemMediaChoices, parseOwnPreferences } from '../src/media-choices';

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
            {
                id: 'a',
                label: 'English',
                language: 'en',
                isDefault: false,
                autoDubbed: false,
                src: null,
            },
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

    it('keeps a switchable rendition source and drops blank ones', () => {
        const parsed = parseItemMediaChoices(
            extras([
                { id: '2', label: 'English', src: '/api/media/proxy/t1', isDefault: true },
                { id: '1', label: 'Japanese', src: '   ' },
            ]),
        );
        expect(parsed.audios.map((audio) => audio.src)).toEqual(['/api/media/proxy/t1', null]);
    });
});

describe('parseOwnPreferences audio choice', () => {
    const frame = (preferences: Record<string, unknown>): WireMessage => ({
        type: 'room:snapshot',
        participants: [{ userId: 'me', preferences }],
    });

    it('reads the stored audio track next to the other keys', () => {
        const stored = parseOwnPreferences(
            frame({ 'item-1': { audioTrackId: '2', textTrackId: null } }),
            'me',
        );
        expect(stored.get('item-1')).toEqual({
            streamId: null,
            textTrackId: null,
            audioTrackId: '2',
        });
    });

    it('drops an entry whose every key is cleared', () => {
        const stored = parseOwnPreferences(
            frame({ 'item-1': { audioTrackId: null, streamId: null, textTrackId: null } }),
            'me',
        );
        expect(stored.has('item-1')).toBe(false);
    });
});

describe('parseItemMediaChoices unavailable captions', () => {
    it('keeps image subtitle labels, skipping malformed entries', () => {
        const parsed = parseItemMediaChoices({
            id: 'item-1',
            unavailableTextTracks: ['Signs (PGS)', '', 7, ' ara '],
        });
        expect(parsed.unavailableCaptions).toEqual(['Signs (PGS)', 'ara']);
    });

    it('is empty when the item has no list', () => {
        expect(parseItemMediaChoices({ id: 'item-1' }).unavailableCaptions).toEqual([]);
    });
});
