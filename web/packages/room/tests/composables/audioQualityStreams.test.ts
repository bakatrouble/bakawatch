// The quality list and the playing source follow the chosen audio: a pinned
// quality of a Jellyfin rendition plays that rendition's own ladder master,
// so the audio pick survives a manual quality.

import type { RoomSocket, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { createPinia, setActivePinia } from 'pinia';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { type EffectScope, effectScope } from 'vue';

import { useViewerMediaPreferences } from '../../src/composables/useViewerMediaPreferences';

type Handler = (message: WireMessage) => void;

function fakeSocket(): { socket: RoomSocket; sent: unknown[]; fire: Handler } {
    const sent: unknown[] = [];
    const handlers = new Map<string, Handler>();
    const socket = {
        on: (type: string, handler: Handler) => {
            handlers.set(type, handler);
            return () => handlers.delete(type);
        },
        send: (message: unknown) => {
            sent.push(message);
            return true;
        },
    } as unknown as RoomSocket;
    const fire: Handler = (message) => handlers.get('room:snapshot')?.(message);
    return { fire, sent, socket };
}

const ITEM = 'item-1';

// A quality ladder as the server lists it: the source, then 720p.
function ladder(
    track: string,
): { adaptive: boolean; height: number; id: string; label: string; src: string }[] {
    return [
        { adaptive: true, height: 1080, id: 'default', label: '1080p', src: `/p/${track}` },
        { adaptive: true, height: 720, id: 'h720', label: '720p', src: `/p/${track}720` },
    ];
}

const AUDIO = [
    {
        autoDubbed: false,
        id: '1',
        isDefault: true,
        label: 'English',
        language: 'en',
        src: '/p/en',
        streams: ladder('en'),
    },
    {
        autoDubbed: false,
        id: '2',
        isDefault: false,
        label: 'German',
        language: 'de',
        src: '/p/de',
        streams: ladder('de'),
    },
];

function snapshot(
    audioTracks: unknown[],
    mediaStreams: unknown[],
    preferences: Record<string, unknown> = {},
): WireMessage {
    return {
        participants: [{ preferences, userId: 'me' }],
        playlist: [{ audioTracks, id: ITEM, mediaStreams, textTracks: [] }],
        type: 'room:snapshot',
    } as WireMessage;
}

const scopes: EffectScope[] = [];

function mount(socket: RoomSocket): ReturnType<typeof useViewerMediaPreferences> {
    const scope = effectScope();
    scopes.push(scope);
    return scope.run(() =>
        useViewerMediaPreferences({
            canSend: () => true,
            getItemId: () => ITEM,
            getPlayer: () => null,
            getRoomId: () => 'room-1',
            getSelfUid: () => 'me',
            socket,
        }),
    ) as ReturnType<typeof useViewerMediaPreferences>;
}

beforeEach(() => {
    setActivePinia(createPinia());
});

afterEach(() => {
    for (const scope of scopes.splice(0)) {
        scope.stop();
    }
});

describe('useViewerMediaPreferences quality follows the audio', () => {
    it('lists the default rendition ladder until another audio is chosen', () => {
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(AUDIO, ladder('en')));
        expect(api.streams.value.map((stream) => stream.id)).toEqual(['default', 'h720']);
        expect(api.streams.value[1].src).toBe('/p/en720');
    });

    it('keeps a pinned quality on the chosen audio own ladder', () => {
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(AUDIO, ladder('en')));
        api.chooseStream('h720');
        expect(api.preferredSrc.value).toBe('/p/en720');

        api.chooseAudio('2');
        expect(api.streamId.value).toBe('h720');
        expect(api.streams.value[1].src).toBe('/p/de720');
        expect(api.preferredSrc.value).toBe('/p/de720');
        expect(api.preferredAudioSrc.value).toBe('/p/de');
    });

    it('plays the chosen audio own source on Auto', () => {
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(AUDIO, ladder('en')));
        api.chooseAudio('2');
        expect(api.streamId.value).toBeNull();
        expect(api.preferredSrc.value).toBeNull();
        expect(api.preferredAudioSrc.value).toBe('/p/de');
        expect(api.streams.value.map((stream) => stream.src)).toEqual(['/p/de', '/p/de720']);
    });

    it('offers no quality of a chosen audio without a ladder', () => {
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        const bare = [AUDIO[0], { ...AUDIO[1], streams: [] }];
        fire(snapshot(bare, ladder('en'), { [ITEM]: { streamId: 'h720' } }));
        expect(api.streamId.value).toBe('h720');
        api.chooseAudio('2');
        expect(api.streams.value).toEqual([]);
        expect(api.preferredSrc.value).toBeNull();
        expect(api.preferredAudioSrc.value).toBe('/p/de');
    });

    it('keeps the item list for a stored paired rendition with no source', () => {
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        const paired = [AUDIO[0], { ...AUDIO[1], src: null, streams: [] }];
        fire(snapshot(paired, ladder('en'), { [ITEM]: { audioTrackId: '2', streamId: 'h720' } }));
        expect(api.streams.value.map((stream) => stream.src)).toEqual(['/p/en', '/p/en720']);
        expect(api.preferredSrc.value).toBe('/p/en720');
        expect(api.preferredAudioSrc.value).toBeNull();
    });
});
