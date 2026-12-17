// Audio choice on the preferences composable: a switchable
// rendition sends audioTrackId, plays its own source, and is published to
// the skin menu; a paired (sourceless) or default rendition plays the room
// source as before.

import type { RoomSocket, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { useSwitchableAudio } from '@bakawatch/player/audio-choices.ts';
import {
    CAPTIONS_OFF_SELECTION,
    DEFAULT_CAPTION_SELECTION,
    captionLabelForSelection,
} from '@bakawatch/player/caption-selection.ts';
import { loadMediaChoice, saveMediaChoice } from '@bakawatch/player/media-choice-storage.ts';
import { parseItemMediaChoices } from '@bakawatch/player/media-choices.ts';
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

function snapshot(audioTracks: unknown[], preferences: Record<string, unknown> = {}) {
    return {
        participants: [{ preferences, userId: 'me' }],
        playlist: [{ audioTracks, id: ITEM, mediaStreams: [], textTracks: [] }],
        type: 'room:snapshot',
    } as WireMessage;
}

const JELLY = [
    { autoDubbed: false, id: '2', isDefault: true, label: 'English', language: 'en', src: null },
    {
        autoDubbed: false,
        id: '1',
        isDefault: false,
        label: 'Japanese',
        language: 'ja',
        src: '/api/media/proxy/ja',
    },
];

const TEXT_TRACKS = [
    {
        id: 'en-1',
        isDefault: true,
        kind: 'subtitles',
        label: 'English',
        language: 'en',
        src: '/api/media/proxy/en',
    },
    {
        id: 'es-2',
        isDefault: false,
        kind: 'subtitles',
        label: 'Spanish',
        language: 'es',
        src: '/api/media/proxy/es',
    },
];

function captionSnapshot(
    textTracks: unknown[],
    preferences: Record<string, unknown> = {},
): WireMessage {
    return {
        participants: [{ preferences, userId: 'me' }],
        playlist: [{ audioTracks: [], id: ITEM, mediaStreams: [], textTracks }],
        type: 'room:snapshot',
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
            audioTrackId: '1',
            itemId: ITEM,
            roomId: 'room-1',
            type: 'viewer:media:preferences',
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
        fire(snapshot([{ id: 'a-en', isDefault: true, label: 'English', language: 'en-US' }]));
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
            audioTrackId: '2',
            itemId: ITEM,
            roomId: 'room-1',
            type: 'viewer:media:preferences',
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

// Mounts with a current item the test can move, as the room page does.
function mountMovable(socket: RoomSocket, item: { id: string }) {
    const scope = effectScope();
    scopes.push(scope);
    return scope.run(() =>
        useViewerMediaPreferences({
            canSend: () => true,
            getItemId: () => item.id,
            getPlayer: () => null,
            getRoomId: () => 'room-1',
            getSelfUid: () => 'me',
            socket,
        }),
    ) as ReturnType<typeof useViewerMediaPreferences>;
}

function twoItemSnapshot(first: unknown, second: unknown): WireMessage {
    return {
        participants: [{ preferences: {}, userId: 'me' }],
        playlist: [first, second],
        type: 'room:snapshot',
    } as WireMessage;
}

describe('useViewerMediaPreferences audio language carry-over', () => {
    beforeEach(() => {
        stubStorage();
    });
    afterEach(() => {
        vi.unstubAllGlobals();
    });

    it('applies the last picked audio language to the next item that has one', () => {
        const { socket, fire } = fakeSocket();
        const item = { id: ITEM };
        const api = mountMovable(socket, item);
        fire(snapshot(JELLY));
        api.chooseAudio('1');
        expect(useDevicePrefsStore().audioLanguage).toBe('ja');

        const nextAudio = [
            {
                autoDubbed: false,
                id: 'n-en',
                isDefault: true,
                label: 'English',
                language: 'en',
                src: null,
            },
            {
                autoDubbed: false,
                id: 'n-ja',
                isDefault: false,
                label: 'Japanese',
                language: 'ja-JP',
                src: '/api/media/proxy/nja',
            },
        ];
        item.id = 'item-2';
        fire(
            twoItemSnapshot(
                { audioTracks: JELLY, id: ITEM, mediaStreams: [], textTracks: [] },
                { audioTracks: nextAudio, id: 'item-2', mediaStreams: [], textTracks: [] },
            ),
        );
        expect(api.audioId.value).toBe('n-ja');
        expect(api.preferredAudioSrc.value).toBe('/api/media/proxy/nja');
    });

    it('restores the same subtitle track by index among several in the language', () => {
        const { socket, fire } = fakeSocket();
        const item = { id: ITEM };
        const api = mountMovable(socket, item);
        const english = [
            {
                id: 'en-a',
                isDefault: true,
                kind: 'subtitles',
                label: 'English',
                language: 'en',
                src: '/api/media/proxy/ena',
            },
            {
                id: 'en-b',
                isDefault: false,
                kind: 'subtitles',
                label: 'English (SDH)',
                language: 'en',
                src: '/api/media/proxy/enb',
            },
        ];
        fire(captionSnapshot(english));
        api.chooseCaption({ kind: 'track', label: 'English (SDH)' });
        expect(useDevicePrefsStore().subtitleIndex).toBe(1);

        const nextEnglish = [
            {
                id: 'x-a',
                isDefault: true,
                kind: 'subtitles',
                label: 'English',
                language: 'en',
                src: '/api/media/proxy/xa',
            },
            {
                id: 'x-b',
                isDefault: false,
                kind: 'subtitles',
                label: 'English (SDH)',
                language: 'en',
                src: '/api/media/proxy/xb',
            },
        ];
        item.id = 'item-2';
        fire(
            twoItemSnapshot(
                { audioTracks: [], id: ITEM, mediaStreams: [], textTracks: english },
                { audioTracks: [], id: 'item-2', mediaStreams: [], textTracks: nextEnglish },
            ),
        );
        expect(api.captionSelection.value).toEqual({ id: 'x-b', kind: 'track' });
    });
});

function offPickFixture() {
    const prefs = useDevicePrefsStore();
    prefs.subtitlesEnabled = 'on';
    prefs.subtitleLanguage = 'es';
    const { socket, sent, fire } = fakeSocket();
    const api = mount(socket);
    fire(captionSnapshot(TEXT_TRACKS, { [ITEM]: { textTrackId: 'es-2' } }));
    return { api, prefs, sent };
}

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
        expect(api.captionSelection.value).toEqual({ id: 'es-2', kind: 'track' });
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
        expect(api.captionSelection.value).toEqual({ id: 'es-2', kind: 'track' });

        prefs.subtitleLanguage = 'fr';
        fire(captionSnapshot(TEXT_TRACKS));
        expect(api.captionSelection.value).toEqual({ id: 'en-1', kind: 'track' });
    });

    it('lets the per-item preference win over the device off state', () => {
        useDevicePrefsStore().subtitlesEnabled = 'off';
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS, { [ITEM]: { textTrackId: 'en-1' } }));
        expect(api.captionSelection.value).toEqual({ id: 'en-1', kind: 'track' });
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
            itemId: ITEM,
            roomId: 'room-1',
            textTrackId: 'es-2',
            type: 'viewer:media:preferences',
        });
        expect(api.captionSelection.value).toEqual({ id: 'es-2', kind: 'track' });
        const prefs = useDevicePrefsStore();
        expect(prefs.subtitlesEnabled).toBe('on');
        expect(prefs.subtitleLanguage).toBe('es');
    });

    it('records off, clears the item track and keeps the language', () => {
        const { api, prefs, sent } = offPickFixture();
        api.chooseCaption({ kind: 'off' });
        expect(sent).toContainEqual({
            itemId: ITEM,
            roomId: 'room-1',
            textTrackId: null,
            type: 'viewer:media:preferences',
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
        expect(api.captionSelection.value).toEqual({ id: 'es-2', kind: 'track' });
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

    it('picks the second of two same-labelled tracks by the label the menu shows for it', () => {
        // Two tracks both named "English": the menu's row for the second one carries the
        // engine label it is given, and the pick must select that track, not the first.
        const twins = [
            {
                id: 'en-1',
                isDefault: true,
                kind: 'subtitles',
                label: 'English',
                language: 'en',
                src: '/api/media/proxy/en1',
            },
            {
                id: 'en-2',
                isDefault: false,
                kind: 'subtitles',
                label: 'English',
                language: 'en-GB',
                src: '/api/media/proxy/en2',
            },
        ];
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(twins));
        const shownLabel = captionLabelForSelection(
            { id: 'en-2', kind: 'track' },
            parseItemMediaChoices({ textTracks: twins }).captions,
        );
        api.chooseCaption({ kind: 'track', label: shownLabel ?? '' });
        expect(api.captionSelection.value).toEqual({ id: 'en-2', kind: 'track' });
        expect(sent).toContainEqual({
            itemId: ITEM,
            roomId: 'room-1',
            textTrackId: 'en-2',
            type: 'viewer:media:preferences',
        });
    });
});

// A map-backed localStorage: the suite runs in node, so the global is stubbed.
function stubStorage(): void {
    const map = new Map<string, string>();
    vi.stubGlobal('localStorage', {
        getItem: (key: string) => map.get(key) ?? null,
        removeItem: (key: string) => void map.delete(key),
        setItem: (key: string, value: string) => void map.set(key, value),
    });
}

describe('useViewerMediaPreferences saved choice', () => {
    // A map-backed localStorage: the suite runs in node, so the global is stubbed.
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
        saveMediaChoice('room-1', ITEM, { audioTrackId: '1', streamId: null, textTrackId: null });
        const { socket, sent, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(JELLY));
        expect(api.audioId.value).toBe('1');
        expect(api.preferredAudioSrc.value).toBe('/api/media/proxy/ja');
        expect(sent).toContainEqual({
            audioTrackId: '1',
            itemId: ITEM,
            roomId: 'room-1',
            type: 'viewer:media:preferences',
        });
    });

    it('prefers the server record over the saved one', () => {
        stubStorage();
        saveMediaChoice('room-1', ITEM, { audioTrackId: '1', streamId: null, textTrackId: null });
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(snapshot(JELLY, { [ITEM]: { audioTrackId: '2' } }));
        expect(api.audioId.value).toBe('2');
    });
});

describe('useViewerMediaPreferences saved caption track', () => {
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
            audioTrackId: null,
            streamId: null,
            textTrackId: 'es-2',
        });
        const { socket, fire } = fakeSocket();
        const api = mount(socket);
        fire(captionSnapshot(TEXT_TRACKS));
        expect(api.captionSelection.value).toEqual({ id: 'es-2', kind: 'track' });
    });
});

describe('useViewerMediaPreferences merged saved choice', () => {
    it('fills the caption track from the saved copy when the server holds only an audio choice', () => {
        const map = new Map<string, string>();
        vi.stubGlobal('localStorage', {
            getItem: (key: string) => map.get(key) ?? null,
            removeItem: (key: string) => void map.delete(key),
            setItem: (key: string, value: string) => void map.set(key, value),
        });
        try {
            saveMediaChoice('room-1', ITEM, {
                audioTrackId: null,
                streamId: null,
                textTrackId: 'es-2',
            });
            const { socket, sent, fire } = fakeSocket();
            const api = mount(socket);
            fire({
                participants: [{ preferences: { [ITEM]: { audioTrackId: '1' } }, userId: 'me' }],
                playlist: [
                    { audioTracks: JELLY, id: ITEM, mediaStreams: [], textTracks: TEXT_TRACKS },
                ],
                type: 'room:snapshot',
            } as WireMessage);
            expect(api.captionSelection.value).toEqual({ id: 'es-2', kind: 'track' });
            expect(sent).toContainEqual({
                itemId: ITEM,
                roomId: 'room-1',
                textTrackId: 'es-2',
                type: 'viewer:media:preferences',
            });
        } finally {
            vi.unstubAllGlobals();
        }
    });
});
