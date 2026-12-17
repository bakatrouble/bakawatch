import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { describe, expect, it } from 'vitest';

import { parseItemMediaChoices, parseOwnPreferences } from '../src/media-choices';

function extras(audioTracks: unknown): Record<string, unknown> {
    return { audioTracks, mediaStreams: [], textTracks: [] };
}

describe('parseItemMediaChoices audio autoDubbed', () => {
    it('marks auto-dubbed renditions', () => {
        const parsed = parseItemMediaChoices(
            extras([
                { id: 'orig', isDefault: true, label: 'English' },
                { autoDubbed: true, id: 'dub', label: 'English (auto)' },
            ]),
        );
        expect(parsed.audios).toHaveLength(2);
        expect(parsed.audios[0]).toMatchObject({ autoDubbed: false, id: 'orig' });
        expect(parsed.audios[1]).toMatchObject({ autoDubbed: true, id: 'dub' });
    });

    it('defaults a missing flag to manual', () => {
        const parsed = parseItemMediaChoices(
            extras([{ id: 'a', isDefault: false, label: 'English', language: 'en' }]),
        );
        expect(parsed.audios).toEqual([
            {
                autoDubbed: false,
                id: 'a',
                isDefault: false,
                label: 'English',
                language: 'en',
                src: null,
                streams: [],
            },
        ]);
    });

    it('only boolean true counts as auto-dubbed', () => {
        const parsed = parseItemMediaChoices(
            extras([
                { autoDubbed: 1, id: 'a', label: 'A' },
                { autoDubbed: 'yes', id: 'b', label: 'B' },
                { autoDubbed: false, id: 'c', label: 'C' },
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
                { id: '2', isDefault: true, label: 'English', src: '/api/media/proxy/t1' },
                { id: '1', label: 'Japanese', src: '   ' },
            ]),
        );
        expect(parsed.audios.map((audio) => audio.src)).toEqual(['/api/media/proxy/t1', null]);
    });

    it('keeps a rendition own quality ladder, empty when it has none', () => {
        const parsed = parseItemMediaChoices(
            extras([
                {
                    id: '2',
                    label: 'German',
                    src: '/api/media/proxy/de',
                    streams: [
                        {
                            adaptive: true,
                            height: 720,
                            id: 'h720',
                            label: '720p',
                            src: '/api/media/proxy/de720',
                        },
                    ],
                },
                { id: '1', label: 'English', src: '/api/media/proxy/en' },
            ]),
        );
        expect(parsed.audios.map((audio) => audio.streams.map((stream) => stream.src))).toEqual([
            ['/api/media/proxy/de720'],
            [],
        ]);
    });
});

const frame = (preferences: Record<string, unknown>): WireMessage => ({
    participants: [{ preferences, userId: 'me' }],
    type: 'room:snapshot',
});

describe('parseOwnPreferences audio choice', () => {
    it('reads the stored audio track next to the other keys', () => {
        const stored = parseOwnPreferences(
            frame({ 'item-1': { audioTrackId: '2', textTrackId: null } }),
            'me',
        );
        expect(stored.get('item-1')).toEqual({
            audioTrackId: '2',
            streamId: null,
            textTrackId: null,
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
