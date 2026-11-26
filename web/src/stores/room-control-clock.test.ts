import { createPinia, setActivePinia } from 'pinia';
import { beforeEach, describe, expect, it } from 'vitest';
import type { WireMessage } from '../realtime/ws';
import { useRoomStore } from './room';

// A room:control frame as the transport hands it to the store (already
// flattened): playback fields at the top level, the clock from the emitter.
function control(generation: number, paused: boolean, positionMs: number): WireMessage {
    return {
        type: 'room:control',
        paused,
        positionMs,
        serverNowMs: 1000 + generation,
        generation,
    } as unknown as WireMessage;
}

function structure(structuralRevision: number, paused: boolean): WireMessage {
    return {
        type: 'room:control',
        paused,
        positionMs: 0,
        serverNowMs: 1000,
        structuralRevision,
    } as unknown as WireMessage;
}

// A structure frame of one room instance (createdAt) at a structural revision.
function instanced(createdAt: number, structuralRevision: number, paused: boolean): WireMessage {
    return {
        type: 'room:control',
        paused,
        positionMs: 0,
        serverNowMs: 1000,
        createdAt,
        structuralRevision,
    } as unknown as WireMessage;
}

// A flattened room:snapshot with one playlist row per name.
function snapshot(structuralRevision: number, createdAt: number, names: string[]): WireMessage {
    return {
        type: 'room:snapshot',
        roomId: 'room-a',
        structuralRevision,
        createdAt,
        playlist: names.map((name) => ({
            id: `id-${name}`,
            name,
            ingestStatus: 'ready',
            ingestError: null,
            isLive: false,
            sourceUrl: `https://example.com/${name}`,
            playableUrl: '',
            thumbnailUrl: null,
            author: null,
            mimeType: null,
        })),
        participants: [],
        actionLog: [],
    } as unknown as WireMessage;
}

describe('room control clock', () => {
    beforeEach(() => {
        setActivePinia(createPinia());
    });

    it('applies frames that move the generation forward', () => {
        const store = useRoomStore();
        store.onControl(control(4, false, 1000), null);
        store.onControl(control(5, true, 2000), null);

        expect(store.playback?.paused).toBe(true);
        expect(store.playback?.positionSec).toBe(2);
    });

    it('drops an older frame that arrives late', () => {
        const store = useRoomStore();
        store.onControl(control(5, true, 2000), null);
        // A stale "playing" frame from before the pause must not regress it.
        store.onControl(control(4, false, 1000), null);

        expect(store.playback?.paused).toBe(true);
        expect(store.playback?.positionSec).toBe(2);
    });

    it('accepts an equal generation (idempotent re-send)', () => {
        const store = useRoomStore();
        store.onControl(control(5, true, 2000), null);
        store.onControl(control(5, true, 2000), null);

        expect(store.playback?.paused).toBe(true);
    });

    it('drops a stale structural revision', () => {
        const store = useRoomStore();
        store.onControl(structure(9, false), null);
        store.onControl(structure(8, true), null);

        expect(store.playback?.paused).toBe(false);
    });

    it('applies a newer structure frame after an older one was dropped', () => {
        const store = useRoomStore();
        store.onControl(structure(9, false), null);
        store.onControl(structure(8, true), null);
        store.onControl(structure(10, true), null);

        expect(store.playback?.paused).toBe(true);
    });

    it('applies the first frame of a recreated room under the same slug', () => {
        const store = useRoomStore();
        store.onControl(instanced(1000, 9, false), null);
        // Deleted and recreated under the same slug: revision restarts at 1.
        store.onControl(instanced(2000, 1, true), null);

        expect(store.playback?.paused).toBe(true);
    });

    it('drops a late frame from the deleted instance after the recreated room is applied', () => {
        const store = useRoomStore();
        store.onControl(instanced(2000, 1, true), null);
        store.onControl(instanced(1000, 10, false), null);

        expect(store.playback?.paused).toBe(true);
    });

    it('drops a stale snapshot so the playlist is not rolled back', () => {
        const store = useRoomStore();
        store.onSnapshot(snapshot(9, 1000, ['newer']));
        store.onSnapshot(snapshot(8, 1000, ['older']));

        expect(store.panelItems.map((item) => item.name)).toEqual(['newer']);
    });

    it('applies a snapshot of a recreated room under the same slug', () => {
        const store = useRoomStore();
        store.onSnapshot(snapshot(9, 1000, ['deleted']));
        store.onSnapshot(snapshot(1, 2000, ['recreated']));

        expect(store.panelItems.map((item) => item.name)).toEqual(['recreated']);
    });

    it('leaving the room clears the clock, so a recreated room starts from its own numbers', () => {
        const store = useRoomStore();
        store.onControl(control(50, true, 2000), null);
        store.resetRoom();
        store.onControl(control(3, false, 500), null);

        expect(store.playback?.paused).toBe(false);
    });
});
