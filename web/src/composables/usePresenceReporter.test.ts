import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PresenceSnapshot } from '../player/sync';
import type { RoomSocket } from '../realtime/ws';
import { IDLE_PRESENCE, PRESENCE_HEARTBEAT_MS, usePresenceReporter } from './usePresenceReporter';

function makeSocket() {
    const send = vi.fn((_message: unknown) => true);
    return { socket: { send } as unknown as RoomSocket, send };
}

function reporterFor(
    socket: RoomSocket,
    player: { getPresenceState: () => PresenceSnapshot | null } | null,
) {
    return usePresenceReporter({
        socket,
        getRoomId: () => 'room-1',
        getPlayer: () => player,
        isJoined: () => true,
        canSend: () => true,
    });
}

describe('usePresenceReporter', () => {
    beforeEach(() => {
        vi.useFakeTimers();
        vi.setSystemTime(1_000_000);
    });

    afterEach(() => {
        vi.useRealTimers();
    });

    it('reports the idle state when no player exists, so a media-less viewer counts', () => {
        const { socket, send } = makeSocket();
        const reporter = reporterFor(socket, null);

        reporter.reportNow();

        expect(send).toHaveBeenCalledTimes(1);
        expect(send).toHaveBeenCalledWith({
            type: 'participant:update',
            roomId: 'room-1',
            paused: IDLE_PRESENCE.paused,
            loading: false,
            error: null,
            currentTimeMs: 0,
        });
    });

    it('keeps the idle heartbeat going on the cadence while no player exists', () => {
        const { socket, send } = makeSocket();
        const reporter = reporterFor(socket, null);

        reporter.reportNow();
        // Inside the heartbeat window nothing new goes out.
        vi.setSystemTime(1_000_000 + PRESENCE_HEARTBEAT_MS - 1);
        reporter.reportNow();
        expect(send).toHaveBeenCalledTimes(1);

        vi.setSystemTime(1_000_000 + PRESENCE_HEARTBEAT_MS);
        reporter.reportNow();
        expect(send).toHaveBeenCalledTimes(2);
        expect(send).toHaveBeenLastCalledWith(
            expect.objectContaining({ type: 'participant:update', paused: true }),
        );
    });

    it('reports the player state when a player exists', () => {
        const { socket, send } = makeSocket();
        const state: PresenceSnapshot = {
            paused: false,
            loading: false,
            error: null,
            currentTimeMs: 4321,
        };
        const reporter = reporterFor(socket, { getPresenceState: () => state });

        reporter.reportNow();

        expect(send).toHaveBeenCalledWith(
            expect.objectContaining({ paused: false, currentTimeMs: 4321 }),
        );
    });

    it('falls back to the idle state when the player has no state yet', () => {
        const { socket, send } = makeSocket();
        const reporter = reporterFor(socket, { getPresenceState: () => null });

        reporter.reportNow();

        expect(send).toHaveBeenCalledWith(
            expect.objectContaining({ paused: true, currentTimeMs: 0 }),
        );
    });
});
