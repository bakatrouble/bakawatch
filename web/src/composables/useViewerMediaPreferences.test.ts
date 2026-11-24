// Audio choice on the preferences composable (SYNC-246): a switchable
// rendition sends audioTrackId, plays its own source, and is published to
// the skin menu; a paired (sourceless) or default rendition plays the room
// source as before.

import { afterEach, describe, expect, it } from 'vitest';
import { type EffectScope, effectScope } from 'vue';
import { useSwitchableAudio } from '../player/audio-choices';
import type { RoomSocket, WireMessage } from '../realtime/ws';
import { useViewerMediaPreferences } from './useViewerMediaPreferences';

type Handler = (message: WireMessage) => void;

function fakeSocket(): { socket: RoomSocket; sent: unknown[]; fire: Handler } {
    const sent: unknown[] = [];
    const handlers = new Map<string, Handler>();
    const socket = {
        send: (message: unknown) => {
            sent.push(message);
            return true;
        },
        on: (type: string, handler: Handler) => {
            handlers.set(type, handler);
            return () => handlers.delete(type);
        },
    } as unknown as RoomSocket;
    const fire: Handler = (message) => handlers.get('room:snapshot')?.(message);
    return { socket, sent, fire };
}

const ITEM = 'item-1';

function snapshot(audioTracks: unknown[], preferences: Record<string, unknown> = {}) {
    return {
        type: 'room:snapshot',
        playlist: [{ id: ITEM, audioTracks, mediaStreams: [], textTracks: [] }],
        participants: [{ userId: 'me', preferences }],
    } as WireMessage;
}

const JELLY = [
    { id: '2', label: 'English', language: 'en', isDefault: true, autoDubbed: false, src: null },
    {
        id: '1',
        label: 'Japanese',
        language: 'ja',
        isDefault: false,
        autoDubbed: false,
        src: '/api/media/proxy/ja',
    },
];

// The composable runs in an effect scope (the suite has no DOM to mount a
// component into); the scope stands in for the component lifecycle.
const scopes: EffectScope[] = [];

function mount(socket: RoomSocket): ReturnType<typeof useViewerMediaPreferences> {
    const scope = effectScope();
    scopes.push(scope);
    return scope.run(() =>
        useViewerMediaPreferences({
            socket,
            getRoomId: () => 'room-1',
            getItemId: () => ITEM,
            getSelfUid: () => 'me',
            getPlayer: () => null,
            canSend: () => true,
        }),
    ) as ReturnType<typeof useViewerMediaPreferences>;
}

afterEach(() => {
    for (const scope of scopes.splice(0)) {
        scope.stop();
    }
});

describe('useViewerMediaPreferences audio choice', () => {
    it('plays the default source until a switchable rendition is chosen', () => {
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(JELLY));
        expect(api.audios.value).toHaveLength(2);
        expect(api.preferredAudioSrc.value).toBeNull();
    });

    it('sends audioTrackId and swaps to the chosen rendition source', () => {
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(JELLY));
        api.chooseAudio('1');
        expect(sent).toContainEqual({
            type: 'viewer:media:preferences',
            roomId: 'room-1',
            itemId: ITEM,
            audioTrackId: '1',
        });
        expect(api.preferredAudioSrc.value).toBe('/api/media/proxy/ja');
    });

    it('ignores a rendition without its own source and an unknown id', () => {
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(JELLY));
        api.chooseAudio('2');
        api.chooseAudio('missing');
        expect(sent).toEqual([]);
        expect(api.audioId.value).toBeNull();
    });

    it('restores the stored choice and publishes only switchable renditions', () => {
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(JELLY, { [ITEM]: { audioTrackId: '1' } }));
        expect(api.audioId.value).toBe('1');
        expect(api.preferredAudioSrc.value).toBe('/api/media/proxy/ja');
        const switchable = useSwitchableAudio();
        expect(switchable.published.value.map((audio) => audio.id)).toEqual(['1']);
        expect(switchable.selectedId.value).toBe('1');
    });

    it('keeps the native menu when the item has no switchable renditions', () => {
        const { socket, fire } = fakeSocket();
        mount(socket);
        fire(snapshot([{ id: 'a-en', label: 'English', language: 'en-US', isDefault: true }]));
        expect(useSwitchableAudio().published.value).toEqual([]);
    });
});
