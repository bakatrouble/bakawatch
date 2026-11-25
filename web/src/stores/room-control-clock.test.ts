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

    it('leaving the room clears the clock, so a recreated room starts from its own numbers', () => {
        const store = useRoomStore();
        store.onControl(control(50, true, 2000), null);
        store.resetRoom();
        store.onControl(control(3, false, 500), null);

        expect(store.playback?.paused).toBe(false);
    });
});
