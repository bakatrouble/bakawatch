// Audio choice on the preferences composable: a switchable
// rendition sends audioTrackId, plays its own source, and is published to
// the skin menu; a paired (sourceless) or default rendition plays the room
// source as before.

import type { RoomSocket, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { useSwitchableAudio } from '@bakawatch/player/audio-choices.ts';
import {
    CAPTIONS_OFF_SELECTION,
    DEFAULT_CAPTION_SELECTION,
} from '@bakawatch/player/caption-selection.ts';
import { loadMediaChoice, saveMediaChoice } from '@bakawatch/player/media-choice-storage.ts';
import { useDevicePrefsStore } from '@bakawatch/shared/stores/device-prefs.ts';
import { createPinia, setActivePinia } from 'pinia';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type EffectScope, effectScope } from 'vue';
import { useViewerMediaPreferences } from '../../src/composables/useViewerMediaPreferences';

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

const TEXT_TRACKS = [
    {
        id: 'en-1',
        label: 'English',
        language: 'en',
        kind: 'subtitles',
        isDefault: true,
        src: '/api/media/proxy/en',
    },
    {
        id: 'es-2',
        label: 'Spanish',
        language: 'es',
        kind: 'subtitles',
        isDefault: false,
        src: '/api/media/proxy/es',
    },
];

function captionSnapshot(
    textTracks: unknown[],
    preferences: Record<string, unknown> = {},
): WireMessage {
    return {
        type: 'room:snapshot',
        playlist: [{ id: ITEM, audioTracks: [], mediaStreams: [], textTracks }],
        participants: [{ userId: 'me', preferences }],
    } as WireMessage;
}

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

beforeEach(() => {
    setActivePinia(createPinia());
});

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

    // The labeled default is a per-track master too; a deliberate
    // pick of it plays its own source, not the item's base source.
    it('plays the labeled default own source when it is picked', () => {
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        const withDefaultSrc = [{ ...JELLY[0], src: '/api/media/proxy/en' }, JELLY[1]];
        fire(snapshot(withDefaultSrc));
        expect(api.preferredAudioSrc.value).toBeNull();
        api.chooseAudio('2');
        expect(sent).toContainEqual({
            type: 'viewer:media:preferences',
            roomId: 'room-1',
            itemId: ITEM,
            audioTrackId: '2',
        });
        expect(api.audioId.value).toBe('2');
        expect(api.preferredAudioSrc.value).toBe('/api/media/proxy/en');
    });

    it('restores a stored pick of the labeled default with its own source', () => {
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        const withDefaultSrc = [{ ...JELLY[0], src: '/api/media/proxy/en' }, JELLY[1]];
        fire(snapshot(withDefaultSrc, { [ITEM]: { audioTrackId: '2' } }));
        expect(api.audioId.value).toBe('2');
        expect(api.preferredAudioSrc.value).toBe('/api/media/proxy/en');
    });

    it('still plays the item base source for the default when it has no own source', () => {
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(JELLY, { [ITEM]: { audioTrackId: '2' } }));
        // The stored id names a rendition that exists, so it is restored; with
        // no source of its own it cannot override the room source.
        expect(api.audioId.value).toBe('2');
        expect(api.preferredAudioSrc.value).toBeNull();
        api.chooseAudio('2');
        expect(sent).toEqual([]);
    });
});

describe('useViewerMediaPreferences subtitle choice', () => {
    it('keeps the item default when neither the item nor the device has a choice', () => {
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS));
        expect(api.captionSelection.value).toEqual(DEFAULT_CAPTION_SELECTION);
        // Applying the default is not a user change: nothing is stored.
        expect(useDevicePrefsStore().subtitlesEnabled).toBeNull();
    });

    it('restores the per-item track preference', () => {
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS, { [ITEM]: { textTrackId: 'es-2' } }));
        expect(api.captionSelection.value).toEqual({ kind: 'track', id: 'es-2' });
    });

    it('starts an item without a preference from the device off state', () => {
        useDevicePrefsStore().subtitlesEnabled = 'off';
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS));
        expect(api.captionSelection.value).toEqual(CAPTIONS_OFF_SELECTION);
    });

    it('starts an item from the preferred language, then the default track', () => {
        const prefs = useDevicePrefsStore();
        prefs.subtitlesEnabled = 'on';
        prefs.subtitleLanguage = 'es';
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS));
        expect(api.captionSelection.value).toEqual({ kind: 'track', id: 'es-2' });

        prefs.subtitleLanguage = 'fr';
        fire(captionSnapshot(TEXT_TRACKS));
        expect(api.captionSelection.value).toEqual({ kind: 'track', id: 'en-1' });
    });

    it('lets the per-item preference win over the device off state', () => {
        useDevicePrefsStore().subtitlesEnabled = 'off';
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS, { [ITEM]: { textTrackId: 'en-1' } }));
        expect(api.captionSelection.value).toEqual({ kind: 'track', id: 'en-1' });
    });

    it('falls back to the device state when the stored track is gone', () => {
        const prefs = useDevicePrefsStore();
        prefs.subtitlesEnabled = 'off';
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS, { [ITEM]: { textTrackId: 'removed' } }));
        expect(api.captionSelection.value).toEqual(CAPTIONS_OFF_SELECTION);
    });

    it('records a picked track per item and per device', () => {
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS));
        api.chooseCaption({ kind: 'track', label: 'Spanish' });
        expect(sent).toContainEqual({
            type: 'viewer:media:preferences',
            roomId: 'room-1',
            itemId: ITEM,
            textTrackId: 'es-2',
        });
        expect(api.captionSelection.value).toEqual({ kind: 'track', id: 'es-2' });
        const prefs = useDevicePrefsStore();
        expect(prefs.subtitlesEnabled).toBe('on');
        expect(prefs.subtitleLanguage).toBe('es');
    });

    it('records off, clears the item track and keeps the language', () => {
        const prefs = useDevicePrefsStore();
        prefs.subtitlesEnabled = 'on';
        prefs.subtitleLanguage = 'es';
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS, { [ITEM]: { textTrackId: 'es-2' } }));
        api.chooseCaption({ kind: 'off' });
        expect(sent).toContainEqual({
            type: 'viewer:media:preferences',
            roomId: 'room-1',
            itemId: ITEM,
            textTrackId: null,
        });
        expect(api.captionSelection.value).toEqual(CAPTIONS_OFF_SELECTION);
        expect(prefs.subtitlesEnabled).toBe('off');
        expect(prefs.subtitleLanguage).toBe('es');
    });

    it('turning captions on resolves the device language without a new item preference', () => {
        const prefs = useDevicePrefsStore();
        prefs.subtitleLanguage = 'es';
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS));
        api.chooseCaption({ kind: 'on' });
        expect(sent).toEqual([]);
        expect(api.captionSelection.value).toEqual({ kind: 'track', id: 'es-2' });
        expect(prefs.subtitlesEnabled).toBe('on');
        expect(prefs.subtitleLanguage).toBe('es');
    });

    it('ignores a pick for a track the item does not list', () => {
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS));
        api.chooseCaption({ kind: 'track', label: 'Klingon' });
        expect(sent).toEqual([]);
        expect(api.captionSelection.value).toEqual(DEFAULT_CAPTION_SELECTION);
        expect(useDevicePrefsStore().subtitlesEnabled).toBeNull();
    });
});

describe('useViewerMediaPreferences saved choice', () => {
    // A map-backed localStorage: the suite runs in node, so the global is stubbed.
    function stubStorage(): void {
        const map = new Map<string, string>();
        vi.stubGlobal('localStorage', {
            getItem: (key: string) => map.get(key) ?? null,
            setItem: (key: string, value: string) => void map.set(key, value),
            removeItem: (key: string) => void map.delete(key),
        });
    }

    afterEach(() => {
        vi.unstubAllGlobals();
    });

    it('saves a chosen rendition per room item', () => {
        stubStorage();
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(JELLY));
        api.chooseAudio('1');
        expect(loadMediaChoice('room-1', ITEM)?.audioTrackId).toBe('1');
    });

    it('restores a saved choice the server has no record of, and sends it back', () => {
        stubStorage();
        saveMediaChoice('room-1', ITEM, { streamId: null, textTrackId: null, audioTrackId: '1' });
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(JELLY));
        expect(api.audioId.value).toBe('1');
        expect(api.preferredAudioSrc.value).toBe('/api/media/proxy/ja');
        expect(sent).toContainEqual({
            type: 'viewer:media:preferences',
            roomId: 'room-1',
            itemId: ITEM,
            audioTrackId: '1',
        });
    });

    it('prefers the server record over the saved one', () => {
        stubStorage();
        saveMediaChoice('room-1', ITEM, { streamId: null, textTrackId: null, audioTrackId: '1' });
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(JELLY, { [ITEM]: { audioTrackId: '2' } }));
        expect(api.audioId.value).toBe('2');
    });
});

describe('useViewerMediaPreferences saved caption track', () => {
    function stubStorage(): void {
        const map = new Map<string, string>();
        vi.stubGlobal('localStorage', {
            getItem: (key: string) => map.get(key) ?? null,
            setItem: (key: string, value: string) => void map.set(key, value),
            removeItem: (key: string) => void map.delete(key),
        });
    }

    afterEach(() => {
        vi.unstubAllGlobals();
    });

    it('saves a chosen caption track per room item', () => {
        stubStorage();
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS));
        api.chooseCaption({ kind: 'track', label: 'Spanish' });
        expect(loadMediaChoice('room-1', ITEM)?.textTrackId).toBe('es-2');
    });

    it('restores a saved caption track the server has no record of', () => {
        stubStorage();
        saveMediaChoice('room-1', ITEM, {
            streamId: null,
            textTrackId: 'es-2',
            audioTrackId: null,
        });
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS));
        expect(api.captionSelection.value).toEqual({ kind: 'track', id: 'es-2' });
    });
});

describe('useViewerMediaPreferences merged saved choice', () => {
    it('fills the caption track from the saved copy when the server holds only an audio choice', () => {
        const map = new Map<string, string>();
        vi.stubGlobal('localStorage', {
            getItem: (key: string) => map.get(key) ?? null,
            setItem: (key: string, value: string) => void map.set(key, value),
            removeItem: (key: string) => void map.delete(key),
        });
        try {
            saveMediaChoice('room-1', ITEM, {
                streamId: null,
                textTrackId: 'es-2',
                audioTrackId: null,
            });
            const { socket, sent, fire } = fakeSocket();
            const api = mount(socket);
            fire({
                type: 'room:snapshot',
                playlist: [
                    { id: ITEM, audioTracks: JELLY, mediaStreams: [], textTracks: TEXT_TRACKS },
                ],
                participants: [{ userId: 'me', preferences: { [ITEM]: { audioTrackId: '1' } } }],
            } as WireMessage);
            expect(api.captionSelection.value).toEqual({ kind: 'track', id: 'es-2' });
            expect(sent).toContainEqual({
                type: 'viewer:media:preferences',
                roomId: 'room-1',
                itemId: ITEM,
                textTrackId: 'es-2',
            });
        } finally {
            vi.unstubAllGlobals();
        }
    });
});
