import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
    logBufferEvent,
    logPlayerTransition,
    logPreferenceSend,
    logRoomJoin,
    logRouteNavigation,
    logSnapshotReceived,
    logSyncDecision,
} from '../../src/telemetry/events';
import { emitTelemetryEvent } from '../../src/telemetry/gate';

vi.mock('../../src/telemetry/gate', () => ({ emitTelemetryEvent: vi.fn() }));

const emit = vi.mocked(emitTelemetryEvent);

function lastAttributes(): Record<string, unknown> {
    expect(emit).toHaveBeenCalled();
    return emit.mock.calls[emit.mock.calls.length - 1][1] as Record<string, unknown>;
}

beforeEach(() => {
    emit.mockClear();
});

describe('buffer telemetry', () => {
    it('buffer events hash the playlist item id and never send it raw', () => {
        logBufferEvent('item-9', 'breathlessly-affable-adjutant');
        const attrs = lastAttributes();
        expect(attrs['item.id-hash']).toBe('b7522078');
        expect(attrs).not.toHaveProperty('playlist.item-id');
        expect(JSON.stringify(attrs)).not.toContain('item-9');
        expect(attrs['room.id']).toBe('breathlessly-affable-adjutant');
    });

    it('buffer events omit the item hash when there is no item', () => {
        logBufferEvent(null);
        const attrs = lastAttributes();
        expect(attrs).not.toHaveProperty('item.id-hash');
        expect(attrs).not.toHaveProperty('playlist.item-id');
    });
});

describe('room slug telemetry', () => {
    it('route navigation carries room.id equal to the slug and no room.id-hash', () => {
        logRouteNavigation('room', 12, 'breathlessly-affable-adjutant');
        const attrs = lastAttributes();
        expect(attrs['room.id']).toBe('breathlessly-affable-adjutant');
        expect(attrs).not.toHaveProperty('room.id-hash');
    });

    it('route navigation omits room.id when there is no room', () => {
        logRouteNavigation('landing', 5);
        expect(lastAttributes()).not.toHaveProperty('room.id');
        expect(lastAttributes()).not.toHaveProperty('room.id-hash');
    });

    it('room.join and room.snapshot-received carry the raw slug', () => {
        logRoomJoin('accepted', undefined, 'breathlessly-affable-adjutant');
        expect(lastAttributes()['room.id']).toBe('breathlessly-affable-adjutant');
        emit.mockClear();
        logSnapshotReceived(3, 7, 'breathlessly-affable-adjutant');
        const attrs = lastAttributes();
        expect(attrs['room.id']).toBe('breathlessly-affable-adjutant');
        expect(attrs).not.toHaveProperty('room.id-hash');
    });

    it('sync decisions and player transitions carry the raw slug', () => {
        logSyncDecision({ actions: [], driftSec: null }, 'breathlessly-affable-adjutant');
        expect(lastAttributes()['room.id']).toBe('breathlessly-affable-adjutant');
        emit.mockClear();
        logPlayerTransition('play', 4.2, undefined, 'breathlessly-affable-adjutant');
        expect(lastAttributes()['room.id']).toBe('breathlessly-affable-adjutant');
    });

    it('item ids stay FNV-1a hashes under item.id-hash', () => {
        logPreferenceSend('item-9', 'streamId');
        const attrs = lastAttributes();
        expect(attrs['item.id-hash']).toBe('b7522078');
        expect(JSON.stringify(attrs)).not.toContain('item-9');
    });

    it('item id hashes are stable for one id and differ between ids', () => {
        logBufferEvent('item-9');
        const first = lastAttributes()['item.id-hash'];
        logBufferEvent('item-9');
        expect(lastAttributes()['item.id-hash']).toBe(first);
        logBufferEvent('item-10');
        expect(lastAttributes()['item.id-hash']).toBe('ce353070');
        expect(first).not.toBe('ce353070');
    });
});
